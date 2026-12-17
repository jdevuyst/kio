//! Verify the selected tools in the same environment that workers receive.
use super::{
    Environment, Version, delegated,
    locate::{Programs, within},
    managed::output,
    recipe::{Recipe, document},
};
use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn rust(
    repo: &Path,
    root: &Path,
    setup: &mut Environment,
    programs: &mut Programs,
    recipe: &Recipe,
    v: &str,
) -> Result<(), String> {
    let rustup = root
        .join("cargo-manager/bin")
        .join(format!("rustup{}", env::consts::EXE_SUFFIX));
    let manifest = document(&repo.join("tools/toolchains/rustup.toml"))?;
    let hash = manifest["platform"][&recipe.platform]["sha256"]
        .as_str()
        .ok_or("missing rustup checksum")?;
    if !delegated::checked(&rustup, hash)? {
        return Err("missing owned rustup".into());
    }
    let query = |args: &[&str]| {
        let mut cmd = Command::new(&rustup);
        setup.apply(&mut cmd);
        output(cmd.args(args))
    };
    let manager = recipe.version("rustup").ok_or("missing rustup pin")?;
    if !query(&["--version"])?.starts_with(&format!("rustup {manager} ")) {
        return Err(format!("expected rustup {manager}"));
    }
    let path = PathBuf::from(query(&["which", "--toolchain", v, "rustc"])?);
    let bin = path
        .parent()
        .filter(|p| p.ends_with("bin"))
        .ok_or("rustc outside bin directory")?;
    let toolchain = bin.parent().ok_or("missing Rust toolchain")?;
    let owned = root
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join("rustup/toolchains");
    within(toolchain, &owned)?;
    programs.add("rustc", path.clone(), toolchain)?;
    programs.siblings(bin, &["rustdoc", "cargo"], toolchain)?;
    if recipe
        .helpers
        .iter()
        .any(|tool| tool.id == "http:kio-verus")
    {
        // Verus invokes rustup to locate the libraries of its release Rust.
        programs.add("rustup", rustup.clone(), &root.join("cargo-manager"))?;
    }
    let suffix = if recipe.environment == "development" {
        String::new()
    } else {
        format!(".{}", recipe.environment)
    };
    let pins = document(&repo.join(format!(".mise/config{suffix}.toml")))?;
    for (key, arg) in [("targets", "target"), ("components", "component")] {
        if let Some(values) = pins["tools"]["rust"][key].as_str() {
            let installed = query(&[arg, "list", "--installed", "--toolchain", v])?;
            for name in values.split(',') {
                if !installed.lines().any(|line| {
                    line == name || (arg == "component" && line.starts_with(&format!("{name}-")))
                }) {
                    return Err(format!("Rust {v} missing {arg} {name}"));
                }
            }
        }
    }
    for (key, name) in [("RUSTC", "rustc"), ("RUSTDOC", "rustdoc")] {
        setup
            .variables
            .insert(key.into(), Some(programs.path(name)?.into()));
    }
    setup
        .variables
        .insert("RUSTUP_TOOLCHAIN".into(), Some(v.into()));
    Ok(())
}

pub(super) const GHCUP_HOME: &str = if cfg!(windows) {
    "ghcup/ghcup"
} else {
    "ghcup/.ghcup"
};

fn ghc_dir(root: &Path, v: &str) -> PathBuf {
    root.join(GHCUP_HOME).join("ghc").join(v)
}

fn java_build(repo: &Path, recipe: &Recipe, version: &str) -> Result<String, String> {
    let pins = document(&repo.join(".mise/mise.lock"))?;
    let key = format!("platforms.{}", recipe.platform);
    let url = pins["tools"]["java"]
        .as_array()
        .and_then(|items| items.iter().find(|entry| entry["version"] == version))
        .and_then(|entry| entry[&key]["url"].as_str())
        .ok_or("missing locked Java artifact")?;
    let build = url
        .split_once("/releases/download/jdk-")
        .and_then(|(_, tail)| tail.split_once('/'))
        .map(|(name, _)| name.replace("%2B", "+"))
        .ok_or("unrecognized Temurin artifact")?;
    if build.is_empty() {
        return Err("missing Temurin build".into());
    }
    Ok(build)
}

pub(super) fn verify(
    repo: &Path,
    root: &Path,
    recipe: &Recipe,
    setup: &mut Environment,
) -> Result<Programs, String> {
    let mut programs = Programs::new(root)?;
    programs.select(setup, recipe)?;
    if let Some(v) = recipe.version("rust") {
        rust(repo, root, setup, &mut programs, recipe, v)?;
    }
    if let Some(v) = recipe.version("ghc") {
        let ghc = ghc_dir(root, v);
        programs.siblings(&ghc.join("bin"), &["ghc", "ghc-pkg"], &ghc)?;
        let cabal = root
            .join("ghcup/cabal")
            .join(recipe.version("cabal-install").ok_or("missing cabal pin")?);
        programs.siblings(&cabal, &["cabal"], &cabal)?;
        if !programs
            .path("cabal")?
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
        {
            return Err("expected an ordinary cabal executable".into());
        }
    }
    programs.apply(setup)?;
    let probe = |name, args: &[&str]| programs.probe(setup, name, args);
    let version = |name| probe(name, &["--version"]);
    for &(name, ref v) in &recipe.versions {
        let ok = match name {
            "mise" | "rustup" => continue,
            "node" => version("node")? == format!("v{v}"),
            "npm:typescript" => version("tsc")? == format!("Version {v}"),
            "npm:pyright" => version("pyright")? == format!("pyright {v}"),
            "python" => {
                version(if cfg!(windows) { "python" } else { "python3" })? == format!("Python {v}")
            }
            "rust" => version("rustc")?.starts_with(&format!("rustc {v} ")),
            "go" => probe("go", &["version"])?.starts_with(&format!("go version go{v} ")),
            "java" => {
                let build = java_build(repo, recipe, v)?;
                version("java")?.contains(&format!("Temurin-{build} "))
                    && probe("javac", &["-version"])?
                        == format!("javac {}", build.split('+').next().unwrap())
            }
            "maven" => version("mvn")?.starts_with(&format!("Apache Maven {v} ")),
            "swift" => {
                version("swift-package")?;
                let text = version("swiftc")?;
                text.split_once("Swift version ")
                    .and_then(|(_, tail)| tail.split_whitespace().next())
                    .and_then(|s| s.parse::<Version>().ok())
                    == Some(v.parse::<Version>()?)
            }
            "ghcup" => probe("ghcup", &["--numeric-version"])? == *v,
            "ghc" => {
                let dir = ghc_dir(root, v).canonicalize().map_err(|e| e.to_string())?;
                within(Path::new(&probe("ghc", &["--print-libdir"])?), &dir)?;
                for pkg in ["base", "text"] {
                    probe("ghc-pkg", &["field", pkg, "version"])?;
                }
                probe("ghc", &["--numeric-version"])? == *v
            }
            "cabal-install" => probe("cabal", &["--numeric-version"])? == *v,
            _ => return Err(format!("missing version probe for {name}")),
        };
        if !ok {
            return Err(format!("version mismatch for {name}, expected {v}"));
        }
    }
    Ok(programs)
}
