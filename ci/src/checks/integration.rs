//! Standalone checks sharing the full compiler build.
use super::{Verdict, hygiene::compiler::Snapshot, repo};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{fs, path::Path, process::Command};

pub(super) fn format_tree(root: &Path, tools: &Snapshot) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let paths = repo::paths(root, &["--", "*.kio", ":(exclude)test-data/"])?;
    if paths.is_empty() {
        return Err("no tracked Kio files outside test-data".into());
    }
    let mut checked = 0;
    let mut skipped = 0;
    let mut errors = Vec::new();
    for path in paths {
        let mut fmt = Command::new(&tools.full);
        fmt.current_dir(root)
            .args(["fmt", "--check"])
            .arg(Path::new(".").join(&path));
        let result = work.output(fmt)?;
        match result.status.code() {
            Some(0) => checked += 1,
            Some(11) => skipped += 1,
            Some(60) => errors.push(format!("non-canonical tracked source: {}", path.display())),
            _ => errors.push(format!(
                "kio fmt --check {} failed ({}): {}{}",
                path.display(),
                result.status,
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            )),
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(format!(
        "{checked} canonical, {skipped} non-parsing files skipped"
    ))
}

pub(super) fn rust_output(root: &Path, tools: &Snapshot) -> Verdict {
    use super::{artifact, source};
    let work = Work::acquire(&schedule_root(root)?)?;
    let fixtures = root.join("test-data");
    let cases = super::fixtures::Goldens::read(root)?.rust_output;
    for (ordinal, case) in cases.iter().enumerate() {
        let dir = fixtures
            .join("goldens/00_success")
            .join(case)
            .join("workdir");
        // Recreate the same path for the second build. Only inputs are
        // copied, so neither pass can reuse an output or a warm cache.
        let build = || -> Result<Vec<u8>, String> {
            let stage = artifact::Stage::create(
                &fixtures,
                &dir,
                &tools.directory(),
                "rust-output",
                ordinal,
            )?;
            let mut cmd = source::command(&tools.full, &stage.0);
            cmd.args(["build", "rust"])
                .env_remove("KIO_DEBUG_TYPED_CACHE_ROOT");
            let result = work.compiler_output(cmd)?;
            if !result.status.success() {
                return Err(format!(
                    "{case}: build rust failed ({})\n{}{}",
                    result.status,
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                ));
            }
            let src = stage.0.join("out/rust/src");
            artifact::validate_tree(&stage.0, &src)?;
            let file = src.join("lib.rs");
            if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
                return Err(format!(
                    "{case}: missing generated Rust source {}",
                    file.display()
                ));
            }
            fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))
        };
        let first = build()?;
        let second = build()?;
        if first != second {
            let offset = first
                .iter()
                .zip(&second)
                .take_while(|(a, b)| a == b)
                .count();
            let line = 1 + first[..offset].iter().filter(|&&b| b == b'\n').count();
            return Err(format!(
                "{case}: out/rust/src/lib.rs changed between cold builds at line {line} (byte {offset}, lengths {} and {})",
                first.len(),
                second.len()
            ));
        }
    }
    Ok(format!(
        "{} identical pairs of cold Rust builds",
        cases.len()
    ))
}
