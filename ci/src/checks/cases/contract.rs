//! Exercise the same inventory and reader check used before a castle draw.
use super::{Coverage, Scratch, Suite, Verdict, Work, cohort, index, schedule_root};
use std::{fs, io, path::Path};

const READER: &str = "host fn read_ascii_line() -> ();\n";

fn fixture(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir.join("workdir/src"))?;
    fs::create_dir_all(dir.join("workdir/deps/remapped/library"))?;
    for name in [
        "README.md",
        "run.args",
        "expected.stdout",
        "expected.stderr",
        "workdir/library.dep.kio",
    ] {
        fs::write(dir.join(name), "")?;
    }
    fs::write(dir.join("expected.exit"), "0\n")?;
    fs::write(
        dir.join("workdir/example.pkg.kio"),
        "pkg example;\n\nbuild {\n  target js {\n    out \"out/js/\";\n    baseline es2020;\n  };\n}\n",
    )?;
    fs::write(dir.join("workdir/src/main.kio"), "")?;
    fs::write(dir.join("workdir/deps/remapped/library/main.kio"), READER)
}

pub(in crate::checks) fn check(root: &Path) -> Verdict {
    let _work = Work::acquire(&schedule_root(root)?)?;
    let scratch = Scratch::create(root)?;
    let group = Suite::Castles.name();
    let corpus = scratch.work().join("test-data").join(group);
    let example = corpus.join("example");
    fixture(&example)
        .and_then(|()| fs::write(corpus.join("README.md"), ""))
        .map_err(|e| format!("creating example castle: {e}"))?;

    let validate = || {
        let registry = index(&scratch.work(), group)?;
        let cases = cohort(&registry, group, Coverage::All)?;
        if cases.len() != 1 || cases[0].name != "example" {
            return Err("expected exactly the example castle".to_owned());
        }
        Ok(())
    };

    validate().map_err(|e| format!("unused dependency reader: {e}"))?;
    fs::write(example.join("workdir/src/main.kio"), READER).map_err(|e| e.to_string())?;
    match validate() {
        Err(e) if e.contains("example") && e.contains("input.stdin") => (),
        Err(e) => return Err(format!("expected a missing input diagnostic, got {e}")),
        Ok(()) => return Err("accepted a consumer reader without input.stdin".into()),
    }
    fs::write(example.join("input.stdin"), "").map_err(|e| e.to_string())?;
    validate().map_err(|e| format!("consumer with input: {e}"))?;
    Ok("only the consumer reader requires input.stdin".into())
}
