//! Regenerate the parser in isolation before testing the three tokenizers.
use super::{Verdict, artifact::Stage, hygiene::compiler::Snapshot, source};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn check(result: Result<Output, String>, name: &str) -> Result<String, String> {
    let out = result.map_err(|e| format!("{name}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!(
            "{name} failed ({})\n{}{}",
            out.status,
            stdout,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(stdout.trim().to_owned())
}

fn copy(source: &Path, dest: &Path, name: &Path) -> Result<(), String> {
    let file = source.join(name);
    let to = dest.join(name);
    let fail = |e| format!("{}: {e}", file.display());
    let meta = file.symlink_metadata().map_err(fail)?;
    if meta.is_dir() {
        fs::create_dir(&to).map_err(fail)?;
        for entry in fs::read_dir(&file).map_err(fail)? {
            copy(source, dest, &name.join(entry.map_err(fail)?.file_name()))?;
        }
    } else if meta.is_file() {
        fs::copy(&file, &to).map_err(fail)?;
    } else {
        return Err(format!("not a regular grammar input: {}", file.display()));
    }
    Ok(())
}

fn verify(source: &Path, generated: &Path) -> Result<(), String> {
    for relative in [
        "grammar.json",
        "node-types.json",
        "parser.c",
        "tree_sitter/alloc.h",
        "tree_sitter/array.h",
        "tree_sitter/parser.h",
    ] {
        let read = |root: &Path| {
            let file = root.join("src").join(relative);
            fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        if read(source)? != read(generated)? {
            return Err(format!("regenerate tools/tree-sitter-kio/src/{relative}"));
        }
    }
    Ok(())
}

pub(super) fn agreement(root: &Path, tools: &Snapshot) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    for generator in [
        "tools/kiodoc-grammar/generate.mjs",
        "tools/textmate-kio/doc-rule.mjs",
    ] {
        let mut cmd = Command::new("node");
        cmd.current_dir(root).args([generator, "--check"]);
        check(work.output(cmd), generator)?;
    }
    let grammar = root.join("tools/tree-sitter-kio");
    let parser = Stage::empty(tools.directory().join("tree-sitter-kio"))?;
    fs::create_dir(parser.0.join("src")).map_err(|e| format!("parser sources: {e}"))?;
    for file in [
        "grammar.js",
        "tree-sitter.json",
        "package.json",
        "queries",
        "src/scanner.c",
        "src/doc_rules.h",
    ] {
        copy(&grammar, &parser.0, Path::new(file))?;
    }
    let mut generate = Command::new("tree-sitter");
    generate.current_dir(&parser.0).arg("generate");
    check(work.output(generate), "tree-sitter generate")?;
    verify(&grammar, &parser.0)?;
    let wasm = tools.directory().join("tree-sitter-kio.wasm");
    let mut build = Command::new("tree-sitter");
    build
        .current_dir(&parser.0)
        .args(["build", "--wasm", "-o"])
        .arg(&wasm);
    check(work.compiler_output(build), "tree-sitter build --wasm")?;

    let driver = root.join("tools/highlight-agreement-js");
    let install = if driver
        .join("package-lock.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        "ci"
    } else {
        "install"
    };
    let mut npm = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
    npm.current_dir(&driver)
        .args([install, "--no-audit", "--no-fund", "--silent"]);
    check(
        work.output(npm),
        "installing highlighting test dependencies",
    )?;
    let mut test = source::command(Path::new("node"), root);
    test.arg(driver.join("check.mjs"))
        .arg(root.join("test-data/highlight-corpus"))
        .arg(wasm)
        .arg(root.join("tools/textmate-kio/kio.tmLanguage.json"))
        .arg(&tools.full);
    check(work.compiler_output(test), "highlight-agreement")
}
