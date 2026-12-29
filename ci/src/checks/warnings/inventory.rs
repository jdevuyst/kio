//! Check all original package roots once, after the last selected host.
//! A successful check in a script's private copy cannot certify an untouched
//! original. Reports for emitted Prime code cannot certify a source either.
use super::Unit;
use crate::diagnostics::{self, Expectations, Observation, resolve};
use kio_ci_scheduler::Work;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn inputs(case: &Path) -> Result<BTreeMap<PathBuf, Vec<PathBuf>>, String> {
    let work = case.join("workdir");
    let mut found = BTreeMap::new();
    let mut pending = vec![case.to_owned()];
    let mut loose = Vec::new();
    while let Some(dir) = pending.pop() {
        if dir.join(".kio-generated").is_file()
            || dir != case && dir.join("expected.exit").is_file()
        {
            continue;
        }
        for entry in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name();
            let bytes = name.as_encoded_bytes();
            if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                let path = entry.path();
                if !crate::corpus::skip_source_directory(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?
                {
                    pending.push(path);
                }
            } else if bytes.ends_with(b".kio") && entry.path().is_file() {
                if bytes.ends_with(b".pkg.kio") {
                    found.insert(dir.clone(), Vec::new());
                } else if dir.starts_with(&work) && crate::corpus::is_module_file(&entry.path()) {
                    loose.push(entry.path());
                }
            }
        }
    }
    if !loose.is_empty() && !found.keys().any(|dir| dir.starts_with(&work)) {
        loose.sort();
        found.insert(work, loose);
    }
    Ok(found)
}

#[derive(Default)]
struct Evidence {
    reports: Vec<Observation>,
    invalid: BTreeSet<Vec<u8>>,
    rejected: BTreeSet<String>,
}

impl Evidence {
    fn collect(case: &Path, dir: &Path, expected: &Expectations) -> Result<Self, String> {
        let mut evidence = Self::default();
        let mut failures = Vec::new();
        for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            let name = path
                .file_name()
                .and_then(|f| f.to_str())
                .ok_or("invalid warning report name")?;
            if let Some(report) = name.strip_prefix("report.") {
                let (command, _) = report
                    .split_once('.')
                    .ok_or("invalid warning report name")?;
                evidence
                    .reports
                    .extend(diagnostics::verify(case, expected, command, &path, false)?);
            } else if name.starts_with("failed.") {
                failures.push(fs::read_to_string(&path).map_err(|e| e.to_string())?);
            } else if name.starts_with("invalid.") {
                evidence
                    .invalid
                    .insert(fs::read(&path).map_err(|e| e.to_string())?);
            }
        }
        if !failures.is_empty() {
            failures.sort();
            return Err(failures.concat());
        }
        Ok(evidence)
    }

    fn checked(&self, root: &Path) -> bool {
        self.invalid.contains(root.as_os_str().as_encoded_bytes())
            || self.reports.iter().any(|r| r.root == root)
    }

    fn require(&self, expected: &Expectations, source_only: bool) -> Result<(), String> {
        let mut failures = Vec::new();
        for (package, entry) in expected {
            if source_only && (entry.source.is_empty() || entry.created_by_script == Some(true)) {
                continue;
            }
            let matching = || self.reports.iter().filter(|r| &r.package == package);
            if matching().next().is_none() && !self.rejected.contains(package) {
                failures.push(format!("unexercised warning expectation for {package}"));
            }
            if source_only {
                continue;
            }
            for (key, outcomes) in &entry.operations {
                for outcome in outcomes.values() {
                    if !matching().any(|r| &r.operation == key && &r.diagnostics == outcome) {
                        failures.push(format!("{package}: {key} never produced {outcome:?}"));
                    }
                }
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("\n"))
        }
    }
}

impl Unit {
    pub(super) fn inventory(
        &self,
        work: &Work,
        compiler: &Path,
        typed: &Path,
        dir: &Path,
    ) -> Result<(), String> {
        let expected = diagnostics::load(&self.case)?;
        let mut evidence = Evidence::collect(&self.case, dir, &expected)?;
        if !self.check_all_roots {
            return evidence.require(&expected, false);
        }
        let mut errors = std::collections::BTreeMap::new();
        for (name, entry) in &expected {
            if let Some(text) = &entry.prime_parse_error {
                let path = self.case.join(name);
                let root = path
                    .parent()
                    .ok_or("missing Prime package parent")?
                    .to_owned();
                if errors.insert(root, (name, text)).is_some() {
                    return Err(format!("{name}: duplicate Prime package expectation"));
                }
            }
        }
        if !errors.is_empty() {
            let mut cmd = super::source::command(compiler, &self.case);
            cmd.arg("--version");
            let version = work.compiler_output(cmd)?;
            if !version.status.success() {
                return Err(format!("compiler version failed ({})", version.status));
            }
            if !version.stdout.starts_with(b"kio-prime ") {
                errors.clear();
            }
        }
        for (index, (path, files)) in inputs(&self.case)?.into_iter().enumerate() {
            let root = resolve(path.clone());
            let prime = errors.get(&path);
            if prime.is_none() && evidence.checked(&root) {
                continue;
            }
            let report = dir.join(format!("report.check.authored-{index}"));
            let mut cmd = super::source::command(compiler, &path);
            if !(self.cache_workdir && expected.is_empty() && path == self.case.join("workdir")) {
                cmd.arg("--no-cache");
            }
            cmd.arg("check")
                .args(files)
                .env("KIO_DEBUG_TYPED_CACHE_ROOT", typed)
                .env("KIO_DEBUG_CORPUS_WARNING_REPORT", &report)
                .env("KIO_DEBUG_CORPUS_WARNING_SCOPE", "full");
            let out = work.compiler_output(cmd)?;
            let code = out.status.code();
            let stderr = String::from_utf8_lossy(&out.stderr);
            if let Some((name, text)) = prime {
                if code != Some(11) || !stderr.contains(text.as_str()) {
                    return Err(format!(
                        "{name}: expected a Prime parse error containing {text:?}, got {}: {stderr}",
                        out.status
                    ));
                }
                evidence.rejected.insert((*name).clone());
                continue;
            }
            match code {
                Some(0 | 90) => {
                    if !report.metadata().is_ok_and(|m| m.len() > 0) {
                        return Err(format!(
                            "{}: package check produced no warning report",
                            root.display()
                        ));
                    }
                    let observed =
                        diagnostics::verify(&self.case, &expected, "check", &report, false)?;
                    if !observed.iter().any(|r| r.root == root) {
                        return Err(format!(
                            "{}: package check produced no warning report for this root",
                            root.display()
                        ));
                    }
                    evidence.reports.extend(observed);
                }
                // Invalid-source cases have a separate error oracle.
                Some(10..=16 | 20 | 30) => {}
                _ => {
                    return Err(format!(
                        "{}: package check failed ({}): {stderr}",
                        root.display(),
                        out.status
                    ));
                }
            }
        }
        evidence.require(&expected, self.source_only())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(
                crate::scratch::new_directory(&std::env::temp_dir(), "warning-inventory-").unwrap(),
            )
        }
        fn write(&self, file: &str, data: &str) {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        fn read(&self) -> Result<(Evidence, Expectations), String> {
            let expected = diagnostics::load(&self.0)?;
            Ok((
                Evidence::collect(&self.0, &self.0.join("reports"), &expected)?,
                expected,
            ))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn source_roots_exclude_outputs_hidden_inputs_and_nested_cases() {
        let f = Fixture::new();
        for name in [
            "workdir/m.kio",
            "a/p.pkg.kio",
            "out/p.pkg.kio",
            "b/target/p.pkg.kio",
            ".cache/p.pkg.kio",
            "other/expected.exit",
            "other/p.pkg.kio",
            "artifacts/.kio-generated",
            "artifacts/sub/p.pkg.kio",
        ] {
            f.write(name, "");
        }
        assert_eq!(
            inputs(&f.0).unwrap(),
            BTreeMap::from([
                (f.0.join("workdir"), vec![f.0.join("workdir/m.kio")]),
                (f.0.join("a"), vec![])
            ])
        );
        f.write("workdir/sub/p.pkg.kio", "");
        assert_eq!(
            inputs(&f.0).unwrap(),
            BTreeMap::from([(f.0.join("workdir/sub"), vec![]), (f.0.join("a"), vec![])])
        );
    }

    #[test]
    fn warning_inventory_sees_packages_inside_source_directories_named_like_outputs() {
        let f = Fixture::new();
        f.write("workdir/app.pkg.kio", "");
        f.write("workdir/lib.dep.kio", "");
        f.write("workdir/out/other.pkg.kio", "");
        f.write("workdir/src/out/generated/.kio-generated", "");
        f.write("workdir/src/out/generated/other.pkg.kio", "");
        let mut expected = BTreeMap::from([(f.0.join("workdir"), vec![])]);
        for dir in ["src/out", "src/target", "deps/remapped/lib/out"] {
            f.write(&format!("workdir/{dir}/nested.pkg.kio"), "");
            expected.insert(f.0.join("workdir").join(dir), vec![]);
        }
        assert_eq!(inputs(&f.0).unwrap(), expected);
    }

    #[test]
    fn source_only_exempts_script_generated_packages_but_requires_authored_ones() {
        let f = Fixture::new();
        let entry = json!({"reason":"covered by this test","source":[["m.kio","LocalBinding",1,2]],"created_by_script":true});
        f.write(
            "expected.warnings.json",
            &json!({"generated":entry}).to_string(),
        );
        assert!(diagnostics::load(&f.0).is_err());
        f.write("run.sh", "");
        let expected = diagnostics::load(&f.0).unwrap();
        let evidence = Evidence::default();
        evidence.require(&expected, true).unwrap();
        assert!(
            evidence
                .require(&expected, false)
                .unwrap_err()
                .contains("generated")
        );
        f.write("expected.warnings.json",r#"{"tracked":{"reason":"unused binding","source":[["tracked.kio","LocalBinding",4,5]]},"other/tracked":{"reason":"separate","operations":{"check":{}}}}"#);
        f.write("other/tracked.pkg.kio", "");
        f.write(
            "reports/report.check.one",
            &json!({"root":f.0.join("other"),"package":"tracked","warnings":[],"operational":{}})
                .to_string(),
        );
        let (evidence, expected) = f.read().unwrap();
        assert!(
            evidence
                .require(&expected, true)
                .unwrap_err()
                .contains("unexercised warning expectation for tracked")
        );
    }

    #[test]
    fn exact_command_outcomes_must_all_occur_and_emitted_reports_never_certify_source() {
        let f = Fixture::new();
        let warning = json!({"path":"src.kio","kind":"LocalBinding","span":{"start":1,"end":4},"declaration":"x"});
        let mut record = json!({"root":f.0,"package":"p","arguments":["build","two words"],"warnings":[warning],"operational":{"signature":true,"cache_write":[]}});
        f.write("expected.warnings.json",r#"{"p":{"reason":"multiple allowed results","source":[["src.kio","LocalBinding",1,4,"x"]],"operations":{"build 'two words'":[{},{"signature":true}]}}}"#);
        f.write("reports/report.build.one", &record.to_string());
        let (evidence, expected) = f.read().unwrap();
        assert!(
            evidence
                .require(&expected, false)
                .unwrap_err()
                .contains("never produced")
        );
        record["operational"]["signature"] = json!(false);
        record["warnings"] = json!([]);
        f.write("reports/emitted.build.two", &record.to_string());
        diagnostics::verify(
            &f.0,
            &expected,
            "build",
            &f.0.join("reports/emitted.build.two"),
            true,
        )
        .unwrap();
        assert!(f.read().unwrap().0.require(&expected, false).is_err());
        f.write("reports/report.build.two", &record.to_string());
        assert!(f.read().err().unwrap().contains("warning set differs"));
        record["warnings"] = json!([warning]);
        f.write("reports/report.build.two", &record.to_string());
        f.read().unwrap().0.require(&expected, false).unwrap();
        record["warnings"] = json!([warning, warning]);
        f.write("reports/report.build.two", &record.to_string());
        assert!(f.read().is_err());
    }

    #[test]
    fn suppressed_script_failures_and_invalid_paths_survive_the_last_host() {
        let f = Fixture::new();
        let root = resolve(f.0.clone()).join("native-ø");
        f.write("reports/failed.1", "script swallowed diagnostic");
        assert!(f.read().err().unwrap().contains("swallowed"));
        fs::remove_file(f.0.join("reports/failed.1")).unwrap();
        fs::write(
            f.0.join("reports/invalid.2"),
            root.as_os_str().as_encoded_bytes(),
        )
        .unwrap();
        let evidence = f.read().unwrap().0;
        assert!(evidence.checked(&root));
        assert!(!evidence.checked(&root.with_file_name("native-é")));
    }
}
