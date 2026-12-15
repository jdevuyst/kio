//! Compare or explicitly regenerate compiler-owned reference files. The
//! normal editor gate still shares each token dump with its other assertions.
use super::{
    Verdict,
    hygiene::compiler::{Build, Snapshot},
    source,
};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const HELP: &str = "Usage: kio-ci test snapshots builtin-docs [-u|--update-expected]
       kio-ci test snapshots highlight-tokens [-u|--update-expected] [FILTER...]
Compare exact bytes by default. Each filter selects fixture names containing it.";

enum Reference {
    Builtins,
    Tokens(PathBuf),
}

impl Reference {
    fn output(&self) -> PathBuf {
        match self {
            Self::Builtins => "docs/guides/builtin-modules.md".into(),
            Self::Tokens(dir) => dir.join("expected.tokens.json"),
        }
    }
    fn render(&self, work: &Work, root: &Path, compiler: &Path) -> Result<Vec<u8>, String> {
        let mut cmd = source::command(compiler, root);
        cmd.arg("debug");
        match self {
            Self::Builtins => cmd.arg("builtin-docs"),
            Self::Tokens(dir) => cmd.arg("tokens").arg(dir.join("source.kio")),
        };
        let out = work.compiler_output(cmd)?;
        if !out.status.success() {
            return Err(format!(
                "rendering {} failed ({}): {}",
                self.output().display(),
                out.status,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(out.stdout)
    }
}

fn tokens(root: &Path, filters: &[&str]) -> Result<Vec<Reference>, String> {
    let relative = Path::new("test-data/highlight-corpus");
    let dirs =
        fs::read_dir(root.join(relative)).map_err(|e| format!("{}: {e}", relative.display()))?;
    let mut cases = Vec::new();
    for dir in dirs {
        let dir = dir.map_err(|e| e.to_string())?;
        if !dir.file_type().map_err(|e| e.to_string())?.is_dir() {
            continue;
        }
        let name = dir.file_name();
        if !filters.is_empty() && !filters.iter().any(|f| name.to_string_lossy().contains(f)) {
            continue;
        }
        if dir
            .path()
            .join("source.kio")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            cases.push(relative.join(name));
        }
    }
    if cases.is_empty() {
        return Err("no matching highlight fixtures".into());
    }
    cases.sort();
    Ok(cases.into_iter().map(Reference::Tokens).collect())
}

fn compare(root: &Path, tools: &Snapshot, items: &[Reference], update: bool) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let mut changed = Vec::new();
    let mut errors = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let name = item.output();
        let target = root.join(&name);
        let bytes = match item.render(&work, root, &tools.full) {
            Ok(bytes) => bytes,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        match fs::read(&target) {
            Ok(old) if old == bytes => continue,
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(format!("{}: {e}", target.display())),
        }
        let staged = tools.directory().join(format!("snapshot-{i}"));
        fs::write(&staged, bytes).map_err(|e| e.to_string())?;
        if update {
            changed.push((staged, target));
        } else {
            let mut diff = Command::new("git");
            diff.current_dir(root)
                .args(["diff", "--no-index", "--no-ext-diff", "--"])
                .arg(&name)
                .arg(&staged);
            let out = work.output(diff)?;
            errors.push(format!(
                "{} is stale\n{}{}",
                name.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    // A failed compiler invocation must never leave a partly refreshed corpus.
    for (staged, target) in &changed {
        fs::rename(staged, target).map_err(|e| format!("{}: {e}", target.display()))?;
        println!("updated {}", target.display());
    }
    Ok(format!(
        "{} snapshots checked, {} updated",
        items.len(),
        changed.len()
    ))
}

pub(super) fn builtin_docs(root: &Path, tools: &Snapshot) -> Verdict {
    compare(root, tools, &[Reference::Builtins], false)
        .map_err(|e| format!("{e}\nRegenerate with kio-ci test snapshots builtin-docs -u"))
}

pub(super) fn run(root: &Path, args: &[String]) -> Result<i32, String> {
    if args == ["--help"] || args == ["-h"] {
        println!("{HELP}");
        return Ok(0);
    }
    let root = &crate::git::worktree(root)?;
    let (kind, rest) = args.split_first().ok_or(HELP)?;
    let mut update = false;
    let mut filters = Vec::new();
    for arg in rest {
        match arg.as_str() {
            "-u" | "--update-expected" if !update => update = true,
            name if !name.starts_with('-') && !name.is_empty() => filters.push(name),
            _ => return Err(HELP.into()),
        }
    }
    let items = match kind.as_str() {
        "builtin-docs" if filters.is_empty() => vec![Reference::Builtins],
        "highlight-tokens" => tokens(root, &filters)?,
        _ => return Err(HELP.into()),
    };
    let build = Build::default();
    match compare(root, build.get(root)?, &items, update) {
        Ok(summary) => {
            println!("{summary}");
            Ok(0)
        }
        Err(e) => {
            eprintln!("{e}");
            Ok(1)
        }
    }
}
