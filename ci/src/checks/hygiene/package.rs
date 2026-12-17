//! Cargo regards the generated manual pair as dirty. Authenticate all
//! other package inputs before making that exception for the source crate.
use super::Workspace;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

const MANUAL: [&str; 4] = ["docs", "specs", "KIO-FOR-AGENTS.md", "TERMINOLOGY.md"];
pub(crate) const GENERATED: [&str; 2] = ["manual/index.tsv", "manual/payload.tar.gz-concat"];

fn clean(root: &Path, paths: &[&str]) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(["diff", "--quiet", "HEAD", "--"])
        .args(paths)
        .output()
        .map_err(|e| format!("git diff: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(()),
        Some(1) => Err(format!(
            "uncommitted changes in package inputs: {}",
            paths.join(", ")
        )),
        _ => Err(format!(
            "cannot check package inputs: {} {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )),
    }
}

fn paths(bytes: &[u8], windows: bool) -> Result<BTreeSet<String>, String> {
    let list = std::str::from_utf8(bytes).map_err(|e| format!("invalid Cargo inventory: {e}"))?;
    let mut names = BTreeSet::new();
    for item in list.split_terminator('\n') {
        let name = if windows {
            item.strip_suffix('\r').unwrap_or(item).replace('\\', "/")
        } else {
            item.to_owned()
        };
        if name.contains(['\\', ':'])
            || name.chars().any(char::is_control)
            || name.split('/').any(|n| matches!(n, "" | "." | ".."))
            || !names.insert(name.clone())
        {
            return Err(format!("invalid or duplicate package path {item:?}"));
        }
    }
    for required in GENERATED.into_iter().chain(["Cargo.toml"]) {
        if !names.contains(required) {
            return Err(format!("missing {required} in Cargo inventory"));
        }
    }
    Ok(names)
}

fn regular(dir: &Path, name: &str) -> Result<(), String> {
    let file = dir.join(name);
    for path in file.ancestors().take_while(|p| p.starts_with(dir)) {
        let meta = path
            .symlink_metadata()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_symlink() || (path == file && !meta.is_file()) {
            return Err(format!(
                "expected regular package files without symlinks: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn verify(dir: &Path, inventory: &[u8]) -> Result<(), String> {
    let files = paths(inventory, cfg!(windows))?;
    let tracked = super::super::repo::git_files(dir, &["--", "."])?;
    let index = tracked.split(|b| *b == 0).collect::<BTreeSet<_>>();
    for name in files {
        if matches!(name.as_str(), ".cargo_vcs_info.json" | "Cargo.toml.orig") {
            continue;
        }
        regular(dir, &name)?;
        if !GENERATED.contains(&name.as_str()) && !index.contains(name.as_bytes()) {
            return Err(format!("untracked package source {name:?}"));
        }
    }
    Ok(())
}

fn archive(json: &[u8]) -> Result<PathBuf, String> {
    let metadata: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| format!("invalid cargo metadata: {e}"))?;
    let target = metadata["target_directory"]
        .as_str()
        .map(Path::new)
        .filter(|p| p.is_absolute())
        .ok_or("missing Cargo target directory")?;
    let version = metadata["packages"]
        .as_array()
        .and_then(|pkgs| pkgs.iter().find(|p| p["name"] == "kio-lang"))
        .and_then(|pkg| pkg["version"].as_str())
        .filter(|v| !v.is_empty() && !v.contains(['/', '\\']))
        .ok_or("missing kio-lang package version")?;
    Ok(target
        .join("package")
        .join(format!("kio-lang-{version}.crate")))
}

fn prepare(root: &Path, workspace: &Workspace, offline: bool) -> Result<(), String> {
    clean(root, &MANUAL)?;
    clean(root, &["kio-rs"])?;
    let cargo = |args: &[&str]| {
        let mut cmd = workspace.tool("cargo", args);
        if offline {
            cmd.env("CARGO_NET_OFFLINE", "true");
        }
        workspace.check(cmd)
    };
    cargo(&[
        "run",
        "--locked",
        "--example",
        "pack_manual",
        "--",
        "--write",
    ])?;
    let list = cargo(&["package", "--list", "--allow-dirty", "--locked"])?;
    verify(&workspace.dir, &list.stdout)?;
    clean(root, &MANUAL)?;
    clean(root, &["kio-rs"])
}

const USAGE: &str = "Usage: kio-ci exec package-kio package|publish [Cargo options]";

fn selection(arg: &std::ffi::OsStr) -> bool {
    let text = arg.to_string_lossy();
    match text.split('=').next().unwrap() {
        "--manifest-path" | "--workspace" | "--package" | "--exclude" => true,
        _ => text
            .strip_prefix('-')
            .is_some_and(|s| s.trim_start_matches(['q', 'v']).starts_with('p')),
    }
}

/// Prepare the same manual for a local archive, a dry run and publication.
/// Keep Cargo in the crate directory so callers cannot switch manifests.
pub fn package_kio(args: &[std::ffi::OsString]) -> Result<i32, String> {
    use std::io::Write;
    if args == ["--help"] || args == ["-h"] {
        println!("{USAGE}");
        return Ok(0);
    }
    if !matches!(
        args.first().and_then(|a| a.to_str()),
        Some("package" | "publish")
    ) {
        return Err(USAGE.into());
    }
    if args.iter().any(|s| selection(s)) {
        return Err("package-kio accepts only the repository kio-lang crate".into());
    }
    let root = crate::toolchain::store::checkout(Path::new("."))?;
    let workspace = Workspace::open(&root, "kio-rs")?;
    let offline = args.iter().any(|s| s == "--offline" || s == "--frozen");
    if let Err(e) = prepare(&root, &workspace, offline) {
        eprintln!("error: {e}");
        return Ok(1);
    }
    let mut cmd = workspace.tool("cargo", &[]);
    cmd.args(args);
    if offline {
        cmd.env("CARGO_NET_OFFLINE", "true");
    }
    if !args.iter().any(|s| s == "--allow-dirty") {
        cmd.arg("--allow-dirty");
    }
    let output = workspace.work.output(cmd)?;
    std::io::stdout()
        .write_all(&output.stdout)
        .map_err(|e| e.to_string())?;
    std::io::stderr()
        .write_all(&output.stderr)
        .map_err(|e| e.to_string())?;
    Ok(output.status.code().unwrap_or(1))
}

pub(super) fn check(root: &Path, workspace: &Workspace) -> Result<(), String> {
    prepare(root, workspace, false)?;
    workspace.cargo(&["package", "--locked", "--no-verify", "--allow-dirty"])?;
    let metadata = workspace
        .check(workspace.tool("cargo", &["metadata", "--format-version", "1", "--no-deps"]))?;
    let mut cmd = workspace.tool(
        "cargo",
        &["run", "--example", "pack_manual", "--", "--check-package"],
    );
    cmd.arg(archive(&metadata.stdout)?);
    workspace.check(cmd)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIST: &str = "Cargo.toml\nmanual/index.tsv\nmanual/payload.tar.gz-concat\n";

    #[test]
    fn only_windows_normalizes_windows_paths() {
        let win = LIST.replace('/', "\\").replace('\n', "\r\n");
        assert_eq!(
            paths(win.as_bytes(), true).unwrap(),
            paths(LIST.as_bytes(), false).unwrap()
        );
        assert!(paths(win.as_bytes(), false).is_err());
        assert!(paths(format!("{win}manual/index.tsv\n").as_bytes(), true).is_err());
    }

    #[test]
    fn require_complete_unambiguous_relative_inventory() {
        for extra in [
            "Cargo.toml",
            "src/../lib.rs",
            "./a",
            "a//b",
            "a\tb",
            "/foo",
            "",
            "D:thing",
            "src/a\u{7f}",
        ] {
            assert!(
                paths(format!("{LIST}{extra}\n").as_bytes(), false).is_err(),
                "{extra:?}"
            );
        }
        for missing in GENERATED.into_iter().chain(["Cargo.toml"]) {
            assert!(paths(LIST.replace(&format!("{missing}\n"), "").as_bytes(), false).is_err());
        }
        assert!(archive(br#"{"packages":[]}"#).is_err());
    }
}
