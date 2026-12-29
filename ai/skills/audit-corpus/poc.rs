//! Inventory candidates for the two manual POC audits. Review declarations in context.
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

fn entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

fn has_package(files: &[PathBuf]) -> bool {
    files
        .iter()
        .any(|path| path.as_os_str().as_encoded_bytes().ends_with(b".pkg.kio") && path.is_file())
}

// Count only files authored by this package. A nested package under
// src/ owns its entire subtree, including its own dependency copies.
fn sources(dir: &Path, result: &mut Vec<PathBuf>) -> io::Result<()> {
    let files = entries(dir)?;
    if has_package(&files) {
        return Ok(());
    }
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() && !path.is_symlink() {
            sources(&path, result)?;
        } else if name.ends_with(".kio")
            && ![".dep.kio", ".pkg.kio", ".sig.kio", ".lock.kio"]
                .iter()
                .any(|s| name.ends_with(s))
            && path.is_file()
        {
            result.push(path);
        }
    }
    Ok(())
}

fn own_modules(package: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let src = package.join("src");
    if has_package(&entries(package)?) && !src.is_symlink() {
        sources(&src, &mut files)?;
    }
    if files.is_empty() {
        return Err(io::Error::other(format!(
            "no package modules under {}",
            package.display()
        )));
    }
    Ok(files)
}

// Kio permits both `pub pure` and `pure pub`.
fn item(line: &str) -> (bool, &str) {
    let line = line.strip_prefix("pure ").unwrap_or(line);
    match line.strip_prefix("pub ") {
        Some(rest) => (true, rest.strip_prefix("pure ").unwrap_or(rest)),
        None => (false, line),
    }
}

fn declaration(line: &str) -> Option<(&str, &str)> {
    let (public, body) = item(line);
    if !public {
        return None;
    }
    let mut words = body.split_whitespace();
    let kind = words.next()?;
    if !matches!(
        kind,
        "fn" | "type" | "lit" | "op" | "op_macro" | "op_var" | "macro" | "rec"
    ) {
        return None;
    }
    let name = words
        .next()?
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .next()?;
    Some((kind, name))
}

// A module serving host requirements may also have an API of its own.
// Keep these candidates in the report for manual classification.
fn rehost_targets(root: &Path) -> io::Result<BTreeSet<PathBuf>> {
    let mut targets = BTreeSet::new();
    for path in entries(root)? {
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with(".dep.kio")
        {
            for line in fs::read_to_string(path)?.lines() {
                if let Some((_, name)) = line
                    .trim()
                    .strip_prefix("rehost ")
                    .and_then(|s| s.split_once(" to "))
                    && let Some(name) = name.strip_suffix(';')
                {
                    targets.insert(PathBuf::from(name.trim()).with_extension("kio"));
                }
            }
        }
    }
    Ok(targets)
}

fn scaffold(relative: &Path) -> bool {
    relative.file_name().unwrap() == "testapi.kio" || relative.iter().any(|p| p == "testapi")
}

fn corpus() -> io::Result<bool> {
    let mut ok = true;
    let mut seen = BTreeSet::new();
    for case in entries(Path::new("test-data/poc"))? {
        let root = case.join("workdir");
        if !case.is_dir() || !root.try_exists()? {
            continue;
        }
        let targets = rehost_targets(&root)?;
        let library = !case.join("WORKED_EXAMPLE").try_exists()?;
        let src = root.join("src");
        let demo = root.join("demo");
        let mut files = own_modules(&root)?;
        if demo.is_dir() && !demo.is_symlink() {
            files.extend(own_modules(&demo)?);
        }
        let (mut ops, mut functions, mut laws) = (0, 0, 0);
        for path in files {
            let text = fs::read_to_string(&path)?;
            let lines: Vec<_> = text.lines().collect();
            let mut report = |line: usize, msg: &str| {
                eprintln!("{}:{line}: {msg}", path.display());
                ok = false;
            };
            if library && !scaffold(path.strip_prefix(&root).unwrap()) {
                for (i, line) in lines.iter().enumerate() {
                    if line.trim() == "import __intrinsics__;" {
                        report(i + 1, "imports __intrinsics__");
                    }
                }
            }
            let Ok(relative) = path.strip_prefix(&src) else {
                // Demo-owned modules only participate in the import check.
                continue;
            };
            println!("{} {} lines", path.display(), lines.len());
            for line in &lines {
                ops += usize::from(line.starts_with("pub op "));
                let (_, body) = item(line);
                functions += usize::from(body.starts_with("fn "));
                laws += usize::from(line.starts_with("equiv "));
            }
            if scaffold(relative) || !seen.insert(path.canonicalize()?) {
                continue;
            }
            let module = lines.iter().position(|line| line.starts_with("mod "));
            if module.is_none() {
                report(1, "missing module directive");
            }
            for (i, line) in lines.iter().enumerate() {
                if i > 0 && lines[i - 1].trim_start().starts_with("///") {
                    continue;
                }
                if Some(i) == module {
                    report(i + 1, "missing module-level /// docs");
                } else if declaration(line).is_some() {
                    if targets.contains(relative) {
                        println!(
                            "{}:{}: review host adapter export {}",
                            path.display(),
                            i + 1,
                            line.trim()
                        );
                    } else {
                        report(i + 1, line.trim());
                    }
                }
            }
        }
        println!("{} ops {ops} fns {functions} equivs {laws}", case.display());
    }
    if seen.is_empty() {
        return Err(io::Error::other("no POC sources found"));
    }
    Ok(ok)
}

fn docs() -> io::Result<bool> {
    let mut ok = true;
    let mut count = 0;
    for path in entries(Path::new("docs/poc"))? {
        if path.extension().is_none_or(|ext| ext != "md") {
            continue;
        }
        count += 1;
        let page = path.display();
        let topic = path.file_stem().unwrap().to_string_lossy();
        let backing = format!("test-data/poc/{topic}/");
        let root = Path::new(&backing).join("workdir");
        let text = fs::read_to_string(&path)?;
        if !text.contains(&backing) {
            eprintln!("{page}: no link to backing {backing}");
            ok = false;
        }
        for link in text.split("](").skip(1) {
            let target = link.split([')', '#', '\n']).next().unwrap();
            if target.is_empty() || target.contains("://") {
                continue;
            }
            if (target.starts_with("../../") || target.ends_with(".md"))
                && !path.parent().unwrap().join(target).try_exists()?
            {
                eprintln!("{page}: dangling link target {target}");
                ok = false;
            }
        }
        if !root.is_dir() {
            eprintln!("{page}: no backing package under {backing}");
            ok = false;
            continue;
        }
        for src in own_modules(&root)? {
            let relative = src.strip_prefix(&root).unwrap();
            if scaffold(relative)
                || src
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .ends_with("_util.kio")
            {
                continue;
            }
            let mut missing = Vec::new();
            let source = fs::read_to_string(&src)?;
            for (kind, name) in source.lines().filter_map(declaration) {
                if !name.is_empty() && !text.contains(name) {
                    missing.push(format!("pub {kind} {name}"));
                }
            }
            if !missing.is_empty() {
                println!(
                    "{page} ({}): review omission of {}",
                    src.display(),
                    missing.join(", ")
                );
            }
        }
    }
    if count == 0 {
        return Err(io::Error::other("no case studies found"));
    }
    Ok(ok)
}

fn main() -> io::Result<ExitCode> {
    let ok = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [arg] if arg == "corpus" => corpus()?,
        [arg] if arg == "docs" => docs()?,
        _ => return Err(io::Error::other("usage: poc corpus|docs")),
    };
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}
