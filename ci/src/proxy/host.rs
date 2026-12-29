//! Compiler admission for tools found on the selected host's search path.
//! Classify only the inexpensive queries that the harness knows about.
use super::{direct, install_as};
use crate::{exec::Tool, toolchain::Environment};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) const NAMES: &[&str] = &[
    "cargo", "rustc", "go", "javac", "javadoc", "mvn", "swiftc", "swift", "ghc", "haddock",
    "cabal", "tsc", "mypy", "pyright",
];

/// Resolve everything before the proxies are put on PATH. Preserve
/// the selected tool name, even when it is a symlink to a manager.
pub fn install_hosts(
    dir: &Path,
    launcher: &Path,
    root: &Path,
    environment: &Environment,
) -> Result<(), String> {
    for &name in NAMES {
        if let Some(tool) = environment.find(name) {
            let tool = std::path::absolute(tool).map_err(|e| format!("resolving {name}: {e}"))?;
            install_as(dir, launcher, root, Some(&tool), name)?;
        }
    }
    Ok(())
}

pub fn install_runner(
    dir: &Path,
    launcher: &Path,
    root: &Path,
    runner: &Path,
) -> Result<PathBuf, String> {
    install_as(dir, launcher, root, Some(runner), "kio-runner")
}

pub(super) fn runner(tool: &Path, args: &[OsString]) -> Result<i32, String> {
    let mut cmd = Command::new(tool);
    let explicit = args
        .iter()
        .any(|s| s == "--package-name" || s.as_encoded_bytes().starts_with(b"--package-name="));
    if !explicit
        && let Some(package) = std::env::var_os("KIO_CI_CASE_PACKAGE").filter(|s| !s.is_empty())
    {
        cmd.arg("--package-name").arg(package);
    }
    cmd.args(args).env_remove("KIO_CI_CASE_PACKAGE");
    direct(cmd)
}

pub(super) fn invoke(
    root: &Path,
    name: &str,
    tool: &Path,
    args: &[OsString],
) -> Result<i32, String> {
    if admit(name, args) {
        Tool::Program(tool.as_os_str().to_owned()).run_compiler(root, args)
    } else {
        let mut cmd = Command::new(tool);
        cmd.args(args);
        direct(cmd)
    }
}

fn admit(name: &str, args: &[OsString]) -> bool {
    match name {
        "rustc" => args != ["--version", "--verbose"],
        "swiftc" | "swift" | "mvn" | "tsc" | "mypy" | "pyright" => args != ["--version"],
        "cabal" => args != ["--version"] && !args.first().is_some_and(|arg| arg == "list-bin"),
        "ghc" => args != ["--numeric-version"] && args != ["--info"],
        "go" => go(args),
        _ => true,
    }
}

// Consume option values before looking for the command. An unknown
// option may itself take a value so the remaining words are ambiguous.
fn go(args: &[OsString]) -> bool {
    let mut words = args.iter().map(|s| s.to_str().unwrap_or_default());
    loop {
        match words.next() {
            Some("-C") => {
                if words.next().is_none() {
                    return true;
                }
            }
            Some(s) if s.starts_with("-C=") => (),
            Some("list") => {
                return words.any(|s| {
                    matches!(
                        s.split_once('=').map_or(s, |v| v.0),
                        "-compiled" | "-export"
                    )
                });
            }
            Some("tool") => return go_tool(words),
            None
            | Some(
                "bug" | "clean" | "doc" | "env" | "fix" | "fmt" | "generate" | "get" | "help"
                | "mod" | "telemetry" | "version" | "work",
            ) => return false,
            _ => return true,
        }
    }
}

fn go_tool<'a>(mut words: impl Iterator<Item = &'a str>) -> bool {
    while let Some(arg) = words.next() {
        match arg {
            "-C" | "-modfile" | "-overlay" => {
                if words.next().is_none() {
                    return true;
                }
            }
            "-modcacherw" | "-n" => (),
            _ if arg.starts_with("-C=")
                || arg.starts_with("-modfile=")
                || arg.starts_with("-overlay=") => {}
            "cover" | "fix" => return false,
            _ => return true,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_queries_are_narrow_and_unfamiliar_commands_are_admitted() {
        for (expected, cases) in [
            (
                false,
                &[
                    "rustc --version --verbose",
                    "swiftc --version",
                    "ghc --info",
                    "ghc --numeric-version",
                    "go env",
                    "go -C dir env",
                    "go -C=dir list ./...",
                    "go tool cover",
                    "go tool -modfile=x -C tools -overlay overlay fix",
                ][..],
            ),
            (
                true,
                &[
                    "cargo check",
                    "javac Fixture.java",
                    "javadoc Fixture.java",
                    "haddock Fixture.hs",
                    "rustc --verbose --version",
                    "rustc --version",
                    "rustc --version --verbose x",
                    "rustc --future-query",
                    "swiftc --version x",
                    "swiftc x --version",
                    "swiftc --future-query",
                    "ghc --numeric-version x",
                    "ghc --info x",
                    "ghc x --info",
                    "ghc --info --numeric-version",
                    "go run .",
                    "go -C dir run .",
                    "go -future dir",
                    "go new-command",
                    "go -C=x list -compiled=true",
                    "go list -export .",
                    "go tool compile",
                    "go tool dist list",
                    "go tool future",
                    "go tool -C dir compile",
                    "go tool -overlay x compile",
                    "go tool -modfile x compile",
                    "go tool -overlay cover",
                    "go tool -new cover",
                ][..],
            ),
        ] {
            for input in cases {
                let mut args = input.split_whitespace();
                let name = args.next().unwrap();
                assert!(NAMES.contains(&name));
                assert_eq!(
                    admit(name, &args.map(OsString::from).collect::<Vec<_>>()),
                    expected,
                    "{input}"
                );
            }
        }
    }
}
