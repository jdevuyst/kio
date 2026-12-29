//! Collect the union of library, selected golden and POC profiles.
//! The Node analyzer owns Rust source mapping and LLVM counter semantics.
use super::{Build, Report, io};
use kio_ci_scheduler::Work;
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const NAME: &str = "equiv-eval-reachability";
const HELP: &str = "Usage: kio-ci report run equiv-eval-reachability [--self-test]
Locate unexecuted functions and source ranges in the semantic normalizer.";

fn analyzer(root: &Path, action: &str) -> Command {
    let mut cmd = Command::new("node");
    cmd.current_dir(root)
        .arg(root.join("ci/reports/lib/equiv-eval-reachability.mjs"))
        .arg(action);
    cmd
}
fn source(root: &Path) -> PathBuf {
    root.join("kio-rs/src/normalization.rs")
}
fn modules(root: &Path) -> PathBuf {
    root.join("ci/reports/normalizer-semantic-sources.txt")
}

pub(crate) fn self_test(root: &Path, work: &Work) -> Result<String, String> {
    let mut cmd = analyzer(root, "self-test");
    cmd.arg(source(root)).arg(modules(root));
    let out = work.output(cmd)?;
    if !out.status.success() {
        return Err(format!(
            "normalizer analyzer: {} {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

pub(crate) fn run(root: &Path, args: &[OsString]) -> Result<i32, String> {
    match args {
        [x] if x == "--help" || x == "-h" => {
            println!("{HELP}");
            return Ok(0);
        }
        [x] if x == "--self-test" => {
            let work = Work::acquire(&crate::exec::schedule_root(root)?)?;
            print!("{}", self_test(root, &work)?);
            return Ok(0);
        }
        [] => {}
        _ => return Err(HELP.into()),
    }
    let report = Report::new(root, NAME, Build::Library)?;
    let out = &report.output;
    let mut inventory = analyzer(root, "inventory");
    inventory
        .arg(root.join("test-data/goldens"))
        .arg(root.join("test-data/poc"))
        .arg(out);
    report.checked(inventory, "inventory.log", Some("counts.txt"))?;
    let goldens = selected(out, "goldens")?;
    let pocs = selected(out, "pocs")?;
    let counts = fs::read_to_string(out.join("counts.txt")).map_err(io)?;
    if counts.trim() != format!("{} {}", goldens.len(), pocs.len()) {
        return Err("invalid inventory cardinalities".into());
    }
    eprintln!(
        "Measuring library tests, goldens ({}) and POCs ({})",
        goldens.len(),
        pocs.len()
    );
    library(&report)?;
    cohort(&report, "golden", "goldens", &goldens)?;
    cohort(&report, "poc", "poc", &pocs)?;
    let mut stage = analyzer(root, "stage-unit");
    stage.arg(out.join("lib-build.jsonl")).arg(&report.target);
    report.checked(stage, "stage-unit.log", None)?;
    profiles(&report, "complete")?;
    let saved = out.join("profiles");
    fs::create_dir(&saved).map_err(io)?;
    for file in fs::read_dir(&report.target).map_err(io)? {
        let file = file.map_err(io)?;
        if file.path().extension().is_some_and(|s| s == "profraw") {
            fs::copy(file.path(), saved.join(file.file_name())).map_err(io)?;
        }
    }
    report.export("lcov", "coverage-union.lcov")?;
    report.export("json", "coverage-union.json")?;
    let main = analyze(&report, false)?;
    let submodules = analyze(&report, true)?;
    for status in [main, submodules] {
        if status != 0 && status != 2 {
            return Ok(status);
        }
    }
    if main == 2 || submodules == 2 {
        return Ok(2);
    }
    report.finish(true)?;
    Ok(0)
}

fn profiles(report: &Report, phase: &str) -> Result<(), String> {
    let mut cmd = analyzer(report.root, "profiles");
    cmd.arg(&report.target).arg(phase);
    let data = (phase == "complete").then_some("profile-counts.txt");
    report.checked(cmd, &format!("profiles-{phase}.log"), data)
}

fn library(report: &Report) -> Result<(), String> {
    let flags = report.instrument()?;
    let mut build = report.compile(&flags, "test");
    build.args([
        "--no-run",
        "--lib",
        "--message-format=json-render-diagnostics",
    ]);
    report.checked(build, "lib-build.log", Some("lib-build.jsonl"))?;
    let mut bins = report.compile(&flags, "build");
    bins.args(["--bin", "kio", "--bin", "kio-prime"]);
    report.checked(bins, "bins-build.log", None)?;

    // Unit tests inspect the available bin targets. Keep the measured
    // executables out of that directory until the suite finishes.
    let saved = ["kio", "kio-prime"]
        .map(|name| (report.binary(name), report.output.join("work").join(name)));
    for (bin, aside) in &saved {
        fs::rename(bin, aside).map_err(io)?
    }
    let mut clean = report.command(report.helper.scheduled(&report.launcher));
    clean
        .env("CARGO_LLVM_COV_TARGET_DIR", &report.target)
        .args(["clean", "--profraw-only"]);
    report.checked(clean, "profile-clean.log", None)?;
    profiles(report, "empty")?;
    let mut tests = report.compile(&flags, "test");
    tests
        .arg("--lib")
        .env("LLVM_PROFILE_FILE", super::profile(&report.target, "unit"));
    report.checked(tests, "unit.log", None)?;
    for (bin, aside) in &saved {
        fs::rename(aside, bin).map_err(io)?
    }
    Ok(())
}

fn selected(out: &Path, suite: &str) -> Result<BTreeSet<String>, String> {
    let raw = fs::read_to_string(out.join(format!("selected-{suite}.txt"))).map_err(io)?;
    let names: BTreeSet<String> = raw.lines().map(str::to_owned).collect();
    if names.is_empty() || names.contains("") || names.len() != raw.lines().count() {
        return Err(format!("empty or repeated {suite} selection"));
    }
    Ok(names)
}

fn cohort(
    report: &Report,
    label: &str,
    suite: &str,
    names: &BTreeSet<String>,
) -> Result<(), String> {
    let mut test = report.tests(label);
    test.env("KIO_PRIME_BIN", report.binary("kio-prime"))
        .args(["--impls=js", "--impl-version=upper"])
        .arg(format!(
            "--cache-base={}",
            report
                .output
                .join("work")
                .join(format!("{label}-cache"))
                .display()
        ))
        .args(names.iter().map(|name| format!("{suite}/{name}")));
    let log = format!("{label}.log");
    let status = report.log(test, &log, None)?;
    if status != 0 {
        return Err(format!(
            "{suite} failed, see {}",
            report.output.join(log).display()
        ));
    }
    let text = fs::read_to_string(report.output.join(log)).map_err(io)?;
    verify(suite, names, &text)
}

fn verify(suite: &str, names: &BTreeSet<String>, log: &str) -> Result<(), String> {
    let mut pending = BTreeSet::new();
    for name in names {
        pending.insert(format!("{suite}/{name}"));
        if suite == "poc" {
            pending.insert(format!("{suite}/{name} [lint]"));
        }
    }
    for line in log.lines() {
        if let Some((id, _)) = line.strip_prefix("PASS ").and_then(|s| s.split_once(": "))
            && !pending.remove(id)
        {
            return Err(format!("unexpected or repeated coverage result: {id}"));
        }
    }
    if !pending.is_empty() {
        return Err(format!("missing coverage results: {pending:?}"));
    }
    Ok(())
}

fn analyze(report: &Report, submodules: bool) -> Result<i32, String> {
    let out = &report.output;
    let (action, file, locator) = if submodules {
        (
            "analyze-modules",
            "equiv-eval-submodules.json",
            "submodules-locator.txt",
        )
    } else {
        ("analyze", "equiv-eval-reachability.json", "locator.txt")
    };
    let mut cmd = analyzer(report.root, action);
    cmd.arg(out.join("coverage-union.lcov"))
        .arg(out.join("coverage-union.json"));
    let src = if submodules {
        report.root.join("kio-rs")
    } else {
        source(report.root)
    };
    cmd.arg(&src).arg(&src);
    if submodules {
        cmd.arg(modules(report.root));
    }
    cmd.arg(out.join(file));
    let work = Work::acquire(&crate::exec::schedule_root(report.root)?)?;
    work.children().prepare(&mut cmd)?;
    let status = report.log(cmd, &format!("{action}.log"), Some(locator))?;
    print!("{}", fs::read_to_string(out.join(locator)).map_err(io)?);
    if let Ok(meta) = out.join(file).metadata()
        && meta.len() > 0
    {
        println!("Machine-readable evidence: {}", out.join(file).display());
    } else if status == 0 || status == 2 {
        return Err(format!("missing evidence, see {action}.log"));
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_case_results_include_source_checks() {
        let names = BTreeSet::from(["a".to_owned(), "b".to_owned()]);
        let valid = "PASS goldens/a: ok\nPASS goldens/b: ok\n";
        assert!(verify("goldens", &names, valid).is_ok());
        let progress =
            "60s elapsed  1/2 done  1 active  0 queued  3s since progress  longest goldens/b (20s)";
        let log = format!("{progress}\n{valid}");
        assert!(verify("goldens", &names, &log).is_ok());
        assert!(verify("goldens", &names, &log.replace("PASS goldens/b: ok", "")).is_err());
        assert!(verify("goldens", &names, &valid.replace('b', "a")).is_err());
        assert!(verify("goldens", &names, &valid.replace("PASS", "FAIL")).is_err());
        let pocs = valid.replace("goldens", "poc");
        assert!(verify("poc", &names, &pocs).is_err());
        let complete = format!("{pocs}{}", pocs.replace(": ok", " [lint]: ok"));
        assert!(verify("poc", &names, &complete).is_ok());
        assert!(verify("poc", &names, &complete.replace(" [lint]", " [suite]")).is_err());
        for tag in [" [lint]", " [suite]", " [verify js]"] {
            let wrong = valid.replace("goldens/a:", &format!("goldens/a{tag}:"));
            assert!(verify("goldens", &names, &wrong).is_err(), "{wrong}");
        }
    }
}
