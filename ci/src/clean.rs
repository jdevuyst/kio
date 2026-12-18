//! Only remove build products with a known producer in this checkout.
//! Preserve the launcher, tracked files, personal paths and release output.
mod cases;
use crate::{cache::linked, git, presentation, toolchain::store};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

const HELP: &str = "Usage: kio-ci clean
       kio-ci clean build [cases] [--dry-run]
       kio-ci clean cases [--dry-run]

With no selection, inspect this checkout without changing it.
build removes local compilation products including CI's compiler builds,
generated site and editor files, and project npm installs. It keeps the
running launcher and release bundles.
cases clears private package caches and removes owned code and documentation
in fixture workspaces. This needs kio to inspect package settings. Use
KIO_BIN to override discovery. Only interactive cleanup may offer a build.
Preview with --dry-run. Stop independent builds and editors using these files
before removal. Shared caches and installed toolchains have separate commands.";

fn error(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

// Use an existing worktree-local file as a rendezvous point. A separate
// lock file would make a read-only command leave state in the checkout.
pub(crate) fn guard(root: &Path, exclusive: bool) -> Result<fs::File, String> {
    let path = root.join("ci/Cargo.toml");
    let file = fs::File::open(&path).map_err(|e| error(&path, e))?;
    let result = if exclusive {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    result.map_err(|e| format!("checkout has an active CI command or cleanup: {e}"))?;
    Ok(file)
}

pub fn reader(from: &Path) -> Result<Option<fs::File>, String> {
    // exec can also run outside a source checkout.
    let Ok(root) = store::checkout(from) else {
        return Ok(None);
    };
    if !root.join("ci/Cargo.toml").is_file() {
        return Ok(None);
    }
    guard(&root, false).map(Some)
}

/// Inspect each component, including Windows directory junctions. Callers
/// supply a relative path from a known producer, never a command-line path.
pub(crate) fn local(root: &Path, relative: &Path) -> Result<Option<fs::Metadata>, String> {
    let mut path = root.to_owned();
    let mut result = None;
    for part in relative.components() {
        let std::path::Component::Normal(part) = part else {
            return Err(error(relative, "expected a relative output path"));
        };
        path.push(part);
        match path.symlink_metadata() {
            Ok(meta) if linked(&meta) => {
                return Err(error(&path, "refusing a linked cleanup path"));
            }
            Ok(meta) => result = Some(meta),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(error(&path, e)),
        }
    }
    Ok(result)
}

pub(crate) fn bytes(path: &Path) -> Result<u64, String> {
    measure(path, true)
}

pub(crate) fn measure(path: &Path, protect_checkouts: bool) -> Result<u64, String> {
    let mut stack = vec![path.to_owned()];
    let mut bytes = 0_u64;
    while let Some(p) = stack.pop() {
        let meta = p.symlink_metadata().map_err(|e| error(&p, e))?;
        if protect_checkouts
            && p.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(".git"))
        {
            return Err(error(&p, "refusing to remove a nested checkout"));
        }
        if linked(&meta) {
            continue;
        }
        if meta.is_dir() {
            for item in fs::read_dir(&p).map_err(|e| error(&p, e))? {
                stack.push(item.map_err(|e| error(&p, e))?.path());
            }
        } else if meta.is_file() {
            bytes = bytes.checked_add(meta.len()).ok_or("size overflow")?;
        }
    }
    Ok(bytes)
}

pub(crate) fn untracked(root: &Path, paths: &[PathBuf]) -> Result<(), String> {
    for group in paths.chunks(64) {
        let result = Command::new("git")
            .current_dir(root)
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .args(["--literal-pathspecs", "ls-files", "--cached", "-z", "--"])
            .args(group)
            .output()
            .map_err(|e| format!("cannot check tracked inputs: {e}"))?;
        if !result.status.success() {
            return Err(format!(
                "cannot check tracked inputs: {}",
                String::from_utf8_lossy(&result.stderr)
            ));
        }
        if let Some(path) = result.stdout.split(|b| *b == 0).find(|s| !s.is_empty()) {
            return Err(error(
                &git::path(path)?,
                "refusing to remove tracked content",
            ));
        }
    }
    Ok(())
}

fn project_outputs(project: &Path) -> &'static [&'static str] {
    if project == Path::new("website") {
        &[
            "docs",
            "blog",
            "history",
            ".vitepress/cache",
            ".vitepress/dist",
            ".vitepress/generated",
            ".vitepress/public/wasm",
            ".vitepress/public/blog",
            ".vitepress/public/history-assets",
        ]
    } else if project == Path::new("tools/vscode-kio") {
        &["dist", "parsers", "syntaxes", "test/out", ".vscode-test"]
    } else if project == Path::new("tools/tree-sitter-kio") {
        &["build"]
    } else {
        &[]
    }
}

fn build_paths(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    let mut files = Vec::new();
    paths.push(PathBuf::from("target/verification/lean-cache"));
    let artifacts = Path::new(crate::cache::DRIVER_STORE).join("artifacts");
    if local(root, &artifacts)?.is_some() {
        for entry in fs::read_dir(root.join(&artifacts)).map_err(|e| error(&artifacts, e))? {
            let name = entry.map_err(|e| error(&artifacts, e))?.file_name();
            let bytes = name.as_encoded_bytes();
            if bytes.len() == 64 && bytes.iter().all(u8::is_ascii_hexdigit) {
                files.push(artifacts.join(name).join(crate::cache::DRIVER));
            }
        }
    }
    for manifest in crate::checks::project_manifests() {
        let Some(dir) = manifest.parent() else {
            continue;
        };
        // Keep the distribution workspace and its candidate artifacts together.
        if dir == Path::new("kio-rs/dist") || !local(root, manifest)?.is_some_and(|m| m.is_file()) {
            continue;
        }
        if manifest.ends_with("Cargo.toml") {
            for profile in ["debug", "release", "doc", "tmp"] {
                paths.push(dir.join("target").join(profile));
                if dir == Path::new("kio-repl-wasm") {
                    paths.push(dir.join("target/wasm32-unknown-unknown").join(profile));
                }
            }
            if dir == Path::new("kio-rs") {
                paths.extend(crate::compilers::TEST_TARGETS.map(|target| dir.join(target)));
                files.extend(crate::checks::MANUAL_OUTPUTS.map(|path| dir.join(path)));
            }
        } else if manifest.ends_with("package.json") {
            paths.push(dir.join("node_modules"));
            paths.extend(project_outputs(dir).iter().map(|path| dir.join(path)));
            if dir == Path::new("tools/vscode-kio") {
                files.push(dir.join("LICENSE.txt"));
            }
        }
    }
    let launcher = env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())?;
    let cwd = env::current_dir()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())?;
    let mut selected = Vec::new();
    for rel in paths {
        let Some(meta) = local(root, &rel)? else {
            continue;
        };
        if !meta.is_dir() {
            return Err(error(&rel, "expected a generated directory"));
        }
        let dir = root.join(&rel);
        if cwd.starts_with(&dir) {
            return Err(error(&rel, "contains the current directory"));
        }
        if launcher.starts_with(&dir) {
            // Keep the complete active launcher path, including executables
            // installed inside a profile's deps directory on some platforms.
            for child in fs::read_dir(&dir).map_err(|e| error(&dir, e))? {
                let item = child.map_err(|e| error(&dir, e))?;
                if launcher.starts_with(item.path())
                    || item.file_name().as_encoded_bytes().ends_with(b"-lock")
                {
                    continue;
                }
                selected.push(rel.join(item.file_name()));
            }
        } else {
            selected.push(rel);
        }
    }
    for rel in files {
        if let Some(meta) = local(root, &rel)? {
            if !meta.is_file() {
                return Err(error(&rel, "expected a generated file"));
            }
            selected.push(rel);
        }
    }
    selected.sort();
    untracked(root, &selected)?;
    Ok(selected)
}

struct Builds {
    paths: Vec<(PathBuf, u64)>,
    total: u64,
}

impl Builds {
    fn inspect(root: &Path) -> Result<Self, String> {
        let mut paths = Vec::new();
        let mut total = 0_u64;
        for item in build_paths(root)? {
            let size = bytes(&root.join(&item))?;
            total = total.checked_add(size).ok_or("size overflow")?;
            paths.push((item, size));
        }
        Ok(Self { paths, total })
    }

    fn apply(self, root: &Path, preview: bool) -> Result<(), String> {
        println!("{}", presentation::heading("Checkout build output"));
        let launcher = env::current_exe().map_err(|e| e.to_string())?;
        println!("Keeping the running launcher at {}", launcher.display());
        if !preview {
            let current = build_paths(root)?;
            if !current.iter().eq(self.paths.iter().map(|(p, _)| p)) {
                return Err("build output changed during inspection. Repeat the preview".into());
            }
        }
        for (item, size) in &self.paths {
            println!(
                "  {:>11}  {}",
                presentation::size(*size as u128),
                item.display()
            );
            if preview {
                continue;
            }
            let meta =
                local(root, item)?.ok_or_else(|| error(item, "disappeared during inspection"))?;
            let path = root.join(item);
            let result = if meta.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            };
            result.map_err(|e| error(&path, e))?;
        }
        println!(
            "{} {} B of build output in {} paths.",
            if preview { "Found" } else { "Removed" },
            self.total,
            self.paths.len()
        );
        Ok(())
    }
}

pub fn command(from: &Path, args: &[String]) -> Result<i32, String> {
    if matches!(args,[flag] if matches!(flag.as_str(),"-h"|"--help")) {
        println!("{}", presentation::help(HELP));
        return Ok(0);
    }
    let mut cases = false;
    let mut build = false;
    let mut preview = false;
    for arg in args {
        match arg.as_str() {
            "build" if !build => build = true,
            "cases" if !cases => cases = true,
            "--dry-run" if !preview => preview = true,
            _ => {
                return Err(format!(
                    "invalid or repeated cleanup selection {arg:?}\n{HELP}"
                ));
            }
        }
    }
    if preview && !build && !cases {
        return Err(HELP.into());
    }
    run(from, build, cases, false, preview)
}

pub(crate) fn case_caches(preview: bool) -> Result<i32, String> {
    run(Path::new("."), false, true, true, preview)
}

pub(crate) fn checkout(from: &Path) -> Result<std::path::PathBuf, String> {
    let root = git::worktree(from)?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if store::checkout(from)?
        .canonicalize()
        .map_err(|e| e.to_string())?
        != root
    {
        return Err("Git worktree differs from the current checkout".into());
    }
    local(&root, Path::new("ci/Cargo.toml"))?;
    let manifest = root.join("ci/Cargo.toml");
    let project = fs::read_to_string(&manifest).map_err(|e| error(&manifest, e))?;
    if toml::from_str::<toml::Value>(&project)
        .ok()
        .as_ref()
        .and_then(|doc| doc.get("package"))
        .and_then(|pkg| pkg.get("name"))
        .and_then(toml::Value::as_str)
        != Some("kio-ci")
    {
        return Err(error(&manifest, "expected the Kio CI checkout"));
    }
    Ok(root)
}

fn run(
    from: &Path,
    build: bool,
    cases: bool,
    cache_only: bool,
    preview: bool,
) -> Result<i32, String> {
    let root = checkout(from)?;
    let overview = !build && !cases;
    // A consented build takes its own checkout guard. Acquire the exclusive
    // cleanup lock afterwards and inspect the complete plan under that lock.
    let compiler = if cases {
        cases::compiler(&root, preview)?
    } else {
        None
    };
    let _owner = guard(&root, !overview && !preview)?;
    if cases && compiler.is_none() {
        if !crate::checks::case_workspaces(&root)?.is_empty() {
            return Err("case selection changed during discovery. Repeat the preview".into());
        }
        println!("No fixture outputs to clean.");
    }
    let plan = compiler
        .map(|kio| {
            presentation::during("Checking fixture outputs", || {
                cases::Plan::prepare(&root, cache_only, &kio)
            })
        })
        .transpose()?;
    let products = (build || overview)
        .then(|| presentation::during("Inspecting build output", || Builds::inspect(&root)))
        .transpose()?;
    // Case cleanup needs the compiler, which the build selection can remove.
    let result = if let Some(plan) = plan {
        println!("{}", presentation::heading("Fixture workspaces"));
        plan.apply(&root, preview)?
    } else {
        0
    };
    if let Some(products) = products {
        products.apply(&root, preview || overview)?;
    }
    if overview {
        println!("Preview local cleanup with kio-ci clean build --dry-run.");
        cases::summary(&root)?;
        println!("Inspect shared runner artifacts with kio-ci cache info.");
        println!("Inspect shared downloads with kio-ci cache info downloads.");
        println!("Inspect shared development tools with kio-ci toolchain list --installed.");
    }
    Ok(result)
}
