//! Build host artifacts from fresh inputs at the requested baseline.
//! Declaration checks and execution share a single build.
mod python;
use crate::toolchain::Environment;
use kio_ci_scheduler::Work;
pub(super) use python::{Stubs, checker as python_checker, layout as python_layout};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) struct Tool {
    pub cache: Option<crate::cache::Partition>,
    pub version: String,
    pub environment: Environment,
}

impl Tool {
    pub fn runner_label(&self) -> String {
        if super::memory::serial(&self.environment) {
            format!("{} (javac Serial GC)", self.version)
        } else {
            self.version.clone()
        }
    }

    pub fn check_typescript(
        &self,
        work: &Work,
        root: &Path,
        declaration: &Path,
    ) -> Result<(), String> {
        let mut cmd = self.environment.command();
        cmd.current_dir(root)
            .args(["--strict", "--noEmit"])
            .arg(declaration);
        let result = work.compiler_output(cmd)?;
        if !result.status.success() {
            return Err(format!(
                "tsc {} --strict --noEmit {} failed ({})\n{}{}",
                self.version,
                declaration.display(),
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        Ok(())
    }
}

pub(super) enum Declarations {
    TypeScript(PathBuf),
    Python(PathBuf),
}

pub(super) fn plan(
    work: &Work,
    compiler: &Path,
    root: &Path,
    target: &str,
    baseline: &str,
    nested: bool,
) -> Result<Vec<(PathBuf, Declarations)>, String> {
    let rows = output_plan(work, compiler, root, target)?;
    outputs(root, target, baseline, nested, &rows)
}

fn output_plan(
    work: &Work,
    compiler: &Path,
    root: &Path,
    target: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let mut cmd = Command::new(compiler);
    cmd.current_dir(root)
        .args(["debug", "build-output-plan", target])
        .env_remove("KIO_TARGET")
        .env_remove("KIO_RUNNER");
    let out = work.compiler_output(cmd)?;
    if !out.status.success() {
        return Err(format!(
            "cannot read {target} output plan: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("invalid output plan: {e}"))
}

fn outputs(
    root: &Path,
    target: &str,
    baseline: &str,
    nested: bool,
    rows: &[serde_json::Value],
) -> Result<Vec<(PathBuf, Declarations)>, String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut declarations = Vec::new();
    for row in rows {
        let package = row["package_root"]
            .as_str()
            .map(Path::new)
            .ok_or_else(|| format!("missing {target} package root"))?;
        let relative = package
            .strip_prefix(root)
            .map_err(|_| format!("unexpected {target} package root {}", package.display()))?;
        if (!nested && package != root)
            || relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            || !seen.insert(package)
        {
            return Err(format!(
                "unexpected {target} package root {}",
                package.display()
            ));
        }
        validate_tree(root, package)?;
        if let Some(output) = declaration(package, target, baseline, row)? {
            declarations.push((package.to_path_buf(), output));
        }
    }
    if !seen.contains(root) {
        return Err(format!("missing {target} output at {}", root.display()));
    }
    Ok(declarations)
}

fn declaration(
    root: &Path,
    target: &str,
    baseline: &str,
    row: &serde_json::Value,
) -> Result<Option<Declarations>, String> {
    declaration_at(root.join("out").join(target), target, target, baseline, row)
}

// The comparison builds a named target in its own directory. Read the
// namespace from that build's manifest, just as for an ordinary build.
pub(super) fn comparison_declarations(
    work: &Work,
    compiler: &Path,
    root: &Path,
    name: &str,
    target: &str,
    baseline: &str,
) -> Result<Option<Declarations>, String> {
    if !matches!(target, "ts" | "python") {
        return Ok(None);
    }
    let rows = output_plan(work, compiler, root, name)?;
    let mut selected = rows
        .iter()
        .filter(|row| row["package_root"].as_str().map(Path::new) == Some(root));
    let row = selected
        .next()
        .ok_or_else(|| format!("missing {name} output at {}", root.display()))?;
    if selected.next().is_some() {
        return Err(format!("duplicate {name} output at {}", root.display()));
    }
    declaration_at(root.join(name), name, target, baseline, row)
}

fn declaration_at(
    expected: PathBuf,
    name: &str,
    target: &str,
    baseline: &str,
    row: &serde_json::Value,
) -> Result<Option<Declarations>, String> {
    if row["target"] != name
        || row["backend"] != target
        || row["baseline"] != baseline
        || row["output_dir"].as_str().map(Path::new) != Some(&expected)
    {
        return Err(format!(
            "expected target {target} with baseline {baseline} in {}: {row}",
            expected.display()
        ));
    }
    if !matches!(target, "ts" | "python") {
        return Ok(None);
    }
    let name = row["namespace"]
        .as_str()
        .filter(|s| !matches!(*s, "" | "." | "..") && !s.contains(['/', '\\', '\0', ':']))
        .ok_or_else(|| format!("invalid {target} namespace"))?;
    Ok(Some(if target == "ts" {
        Declarations::TypeScript(expected.join(format!("{name}.d.ts")))
    } else {
        Declarations::Python(expected.join("src").join(name))
    }))
}

fn regular(file: &Path, language: &str) -> Result<(), String> {
    if file.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        Ok(())
    } else {
        Err(format!(
            "missing regular {language} output {}",
            file.display()
        ))
    }
}

pub(super) fn validate_tree(root: &Path, path: &Path) -> Result<(), String> {
    let mut parent = path;
    while parent != root {
        if !parent.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(format!("expected output directory {}", parent.display()));
        }
        parent = parent.parent().ok_or("output outside the staged package")?;
    }
    Ok(())
}

pub(super) fn require_typescript(declaration: &Path) -> Result<(), String> {
    let name = declaration
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix(".d.ts"))
        .ok_or("invalid declaration path")?;
    let runtime = declaration.with_file_name(format!("{name}.js"));
    regular(declaration, "TypeScript")?;
    regular(&runtime, "TypeScript")
}

/// Copy inputs after dependency materialization. Do not let an earlier
/// build supply a missing declaration or modify a source through a link.
pub(super) struct Stage(pub PathBuf);

impl Stage {
    pub fn empty(path: PathBuf) -> Result<Self, String> {
        fs::create_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Self(path))
    }

    pub fn create(
        fixtures: &Path,
        source: &Path,
        scratch: &Path,
        target: &str,
        ordinal: usize,
    ) -> Result<Self, String> {
        let path = scratch.join(format!("{target}-{ordinal}"));
        let stage = Self::empty(path)?;
        let mut ancestors = Vec::new();
        let root = fixtures
            .canonicalize()
            .map_err(|e| format!("{}: {e}", fixtures.display()))?;
        copy(&root, source, &stage.0, &mut ancestors)
            .map_err(|e| format!("staging {}: {e}", source.display()))?;
        Ok(stage)
    }
}

fn copy(root: &Path, source: &Path, dest: &Path, ancestors: &mut Vec<PathBuf>) -> io::Result<()> {
    let canonical = source.canonicalize()?;
    if !canonical.starts_with(root) {
        return Err(io::Error::other(format!(
            "{} resolves outside test-data",
            source.display()
        )));
    }
    let meta = canonical.metadata()?;
    if meta.is_file() && !ancestors.is_empty() {
        return fs::copy(canonical, dest).map(|_| ());
    }
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "unexpected fixture at {}",
            source.display()
        )));
    }
    if ancestors.contains(&canonical) {
        return Err(io::Error::other(format!(
            "cyclic link at {}",
            source.display()
        )));
    }
    if !ancestors.is_empty() {
        fs::create_dir(dest)?;
    }
    let entries = fs::read_dir(&canonical)?;
    ancestors.push(canonical);
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if name == "out" && (ancestors.len() == 1 || has_manifest(source)?) {
            continue;
        }
        copy(root, &entry.path(), &dest.join(name), ancestors)?;
    }
    ancestors.pop();
    Ok(())
}

fn has_manifest(dir: &Path) -> io::Result<bool> {
    for file in dir.read_dir()? {
        let file = file?;
        if file.file_name().as_encoded_bytes().ends_with(b".pkg.kio") && file.file_type()?.is_file()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("cannot remove {}: {e}", self.0.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_and_demo_have_separate_declaration_checks() {
        let stage =
            Stage(crate::scratch::new_directory(&std::env::temp_dir(), "ci-plan-").unwrap());
        let root = &stage.0;
        let demo = root.join("demo");
        fs::create_dir(&demo).unwrap();
        let row = |package: &Path| {
            serde_json::json!({
                "target":"ts", "backend":"ts", "baseline":"v5_0", "namespace":"example",
                "package_root":package, "output_dir":package.join("out/ts")
            })
        };
        let rows = [row(&demo), row(root)];
        let plan = |nested, rows: &[serde_json::Value]| outputs(root, "ts", "v5_0", nested, rows);
        let files = plan(true, &rows).unwrap();
        assert_eq!(files.len(), 2);
        for ((dir, output), expected) in files.iter().zip([&demo, root]) {
            assert_eq!(dir, expected);
            assert!(matches!(output, Declarations::TypeScript(file)
                if file == &dir.join("out/ts/example.d.ts")));
        }
        assert!(plan(false, &rows).is_err());
        assert!(plan(true, &rows[..1]).is_err());
        for invalid in [
            row(root),
            row(&root.join("../sibling")),
            row(root.parent().unwrap()),
        ] {
            assert!(plan(true, &[row(root), invalid]).is_err());
        }
        let mut stale = rows;
        stale[0]["baseline"] = "wrong".into();
        assert!(plan(true, &stale).is_err());
    }
}
