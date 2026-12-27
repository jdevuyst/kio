//! Negative controls for stale imports, hidden assumptions and skipped comparisons.
use super::*;

const PROOF: &str = "'checkedDigit' does not depend on any axioms";

fn compile(lean: &Path, dir: &Path, relative: &str, output: &Path, run: bool) -> Result {
    let mut cmd = Command::new(lean);
    cmd.current_dir(dir)
        .args(["-DwarningAsError=true", "-o"])
        .arg(output);
    if run {
        cmd.arg("--run");
    }
    let result = cmd.arg(relative).output()?;
    if !result.status.success() || (run && String::from_utf8_lossy(&result.stdout).trim() != PROOF)
    {
        return Err(format!("failed Lean control {relative}: {result:?}").into());
    }
    Ok(())
}

pub(in crate::lean) fn check(w: &Workspace<'_>, lean: &Path) -> Result {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let project = root.join("verification/lean");
    fs::create_dir_all(&project)?;
    for item in ["lakefile.toml", "lake-manifest.json", "lean-toolchain"] {
        fs::copy(w.suite.join(item), project.join(item))?;
    }
    for library in ["KioPrime", "KioSurface"] {
        fs::create_dir(project.join(library))?;
        for source in fs::read_dir(w.suite.join(library))? {
            let source = source?;
            if source.path().extension().is_some_and(|s| s == "lean") {
                fs::write(project.join(library).join(source.file_name()), "")?;
            }
        }
    }
    let leaf = project.join("KioPrime/Types.lean");
    fs::write(&leaf, "def digit : Nat := 7\n")?;
    fs::write(
        project.join("KioPrime/Kinding.lean"),
        "import KioPrime.Types\n",
    )?;
    let consumer = project.join("KioPrime/Typing.lean");
    fs::write(
        &consumer,
        "import KioPrime.Kinding\ntheorem checkedDigit : digit = 7 := rfl\n",
    )?;
    let driver = project.join("Correspondence.lean");
    fs::write(
        &driver,
        "import KioPrime.Typing\n#print axioms checkedDigit\ndef main : IO Unit := pure ()\n",
    )?;
    fs::write(
        project.join("axioms.expected"),
        "axiom comparison sentinel\n",
    )?;
    let ambient = root.join("ambient");
    fs::create_dir(&ambient)?;
    fs::copy(
        w.suite.join("lean-toolchain"),
        ambient.join("lean-toolchain"),
    )?;
    fs::write(
        ambient.join("ForeignProof.lean"),
        "theorem foreignProof : True := True.intro\n",
    )?;
    compile(
        lean,
        &ambient,
        "ForeignProof.lean",
        &ambient.join("ForeignProof.olean"),
        false,
    )?;
    let failure = |expected: &str| -> Result<String> {
        let out = Command::new(std::env::current_exe()?)
            .args(["lean", "--model-only"])
            .current_dir(root)
            .env("LAKE_CACHE_DIR", root.join("cache"))
            .env("LEAN_PATH", &ambient)
            .output()?;
        let text = String::from_utf8(out.stdout)? + &String::from_utf8(out.stderr)?;
        if out.status.code() != Some(1) || !text.contains(expected) {
            return Err(
                format!("expected {expected:?} from the miniature proof suite\n{text}").into(),
            );
        }
        Ok(text)
    };
    let built = "Built KioPrime.Typing";
    if !failure(PROOF)?.contains(built) || failure(PROOF)?.contains(built) {
        return Err("expected one elaboration in two fresh builds".into());
    }
    let modified = leaf.metadata()?.modified()?;
    fs::write(&leaf, "def digit : Nat := 8\n")?;
    fs::File::options()
        .write(true)
        .open(&leaf)?
        .set_modified(modified)?;
    failure("Typing.lean:2:")?;
    fs::remove_file(&consumer)?;
    failure("bad import 'KioPrime.Typing'")?;
    fs::write(
        &consumer,
        "import ForeignProof\ntheorem checkedDigit : True := foreignProof\n",
    )?;
    failure("Typing.lean:1:0: unknown module prefix 'ForeignProof'")?;
    fs::write(
        &driver,
        "import ForeignProof\n#print axioms foreignProof\ndef main : IO Unit := pure ()\n",
    )?;
    failure("Correspondence.lean:1:0: error: unknown module prefix 'ForeignProof'")?;
    println!(
        "Lean import cache: verified reuse, preserved timestamp, removed source and external import"
    );
    receipts(w, root, lean, &ambient)
}

fn receipts(w: &Workspace<'_>, root: &Path, lean: &Path, ambient: &Path) -> Result {
    let build = root.join("work");
    let suite = root.join("sources");
    let test = Workspace {
        root,
        suite: &suite,
        build: &build,
        inputs: Default::default(),
    };
    fs::create_dir_all(test.objects().join("KioPrime"))?;
    for name in ["KioPrime", ".lake", "frontends"] {
        fs::create_dir_all(suite.join(name))?;
    }
    fs::copy(
        w.suite.join("assumptions.lean.in"),
        suite.join("assumptions.lean.in"),
    )?;
    let output = test.objects().join("KioPrime/Types.olean");
    let helper = suite.join("KioPrime/Types.lean");
    fs::write(&output, "")?;
    fs::write(&helper, "")?;
    fs::write(suite.join(".lake/Hidden.lean"), "")?;
    let report = suite.join("axioms.expected");
    fs::write(&report, format!("{PROOF}\n"))?;
    fs::create_dir(build.join("drivers"))?;
    fs::write(
        suite.join("Run.lean"),
        "theorem checkedDigit : 7 = 7 := rfl\n#print axioms checkedDigit\ndef main : IO Unit := pure ()\naxiom hiddenDriver : False\nprivate theorem concealed : False := hiddenDriver\n",
    )?;
    compile(
        lean,
        &suite,
        "Run.lean",
        &build.join("drivers/Run.olean"),
        true,
    )?;
    let mut checked = Coverage::default();
    checked.record("Run.lean")?;
    checked.record("axioms.expected")?;
    checked.collect(&test, false)?;
    fs::write(suite.join("frontends/example.rs"), "")?;
    fs::write(suite.join("frontends/mod.rs"), "")?;
    checked.collect(&test, true)?;
    let missing = |checks: &Coverage, files: &[&str]| -> Result {
        match checks.collect(&test, false) {
            Err(e) if e.to_string().lines().skip(1).eq(files.iter().copied()) => Ok(()),
            Err(e) => Err(e),
            Ok(_) => Err(format!("missed skipped checks {files:?}").into()),
        }
    };
    missing(&checked, &["frontends/example.rs"])?;
    fs::create_dir(suite.join("mutations"))?;
    fs::write(suite.join("mutations/unregistered.rs"), "")?;
    fs::write(suite.join("pattern.rs"), "")?;
    missing(
        &checked,
        &[
            "frontends/example.rs",
            "mutations/unregistered.rs",
            "pattern.rs",
        ],
    )?;
    if checked.collect(&test, true).is_ok() {
        return Err("model-only run accepted missing Lean checks".into());
    }
    checked.record("pattern.rs")?;
    checked.record("mutations/unregistered.rs")?;
    checked.collect(&test, true)?;
    checked.record("frontends/example.rs")?;
    checked.collect(&test, false)?;
    fs::write(suite.join("KioPrime/probe.rs"), "")?;
    checked.collect(&test, true)?;
    missing(&checked, &["KioPrime/probe.rs"])?;
    test.inputs.borrow_mut().insert("KioPrime/probe.rs".into());
    checked.collect(&test, false)?;
    for (row, reason) in [
        ("", "empty axiom review"),
        (
            "'checkedDigit' depends on axioms: [propext, skippedCheck]",
            "unexpected axiom \"skippedCheck\"",
        ),
        (
            "'checkedDigit' depends on axioms: [sorryAx]",
            "unexpected axiom \"sorryAx\"",
        ),
        ("'checkedDigit' depends on axioms: ", "invalid axiom report"),
    ] {
        fs::write(&report, row)?;
        if !matches!(checked.collect(&test,false),Err(e) if e.to_string().contains(reason)) {
            return Err(format!("expected {reason} in {row:?}").into());
        }
    }
    fs::write(&report, format!("{PROOF}\n"))?;
    fs::write(
        &helper,
        "axiom skippedCheck : False\nprivate theorem unused : False := skippedCheck\n",
    )?;
    compile(lean, &suite, "KioPrime/Types.lean", &output, false)?;
    let lib = checked.collect(&test, false)?;
    for (out, axiom) in [
        (inspect(&test, lean, &lib.imports, &[])?, "skippedCheck"),
        (inspect(&test, lean, &[], &lib.drivers)?, "hiddenDriver"),
    ] {
        let text = String::from_utf8(out.stdout)? + &String::from_utf8(out.stderr)?;
        if out.status.code() != Some(1)
            || !text.contains(&format!("unproved declaration {axiom}"))
            || !text.contains(&format!("unexpected assumption {axiom} in"))
        {
            return Err(format!("expected rejection of unreported {axiom}\n{text}").into());
        }
    }
    for file in [
        "KioPrime/Unused.lean",
        "KioPrime/Unused.olean",
        "extra-axioms.expected",
    ] {
        fs::write(suite.join(file), "")?;
    }
    fs::write(ambient.join("Unused.olean"), "")?;
    checked.completed.remove(Path::new("Run.lean"));
    missing(
        &checked,
        &["KioPrime/Unused.lean", "Run.lean", "extra-axioms.expected"],
    )?;
    println!(
        "Lean inventory: detected hidden assumptions, invalid reports, missing imports and skipped checks"
    );
    Ok(())
}
