//! Rust workspaces have separate manifests, lock policies and feature
//! boundaries. Run every step in the owning workspace.
pub(super) mod compiler;
pub(super) mod package;
pub(super) mod portability;
pub(super) mod reports;
pub(super) mod tools;

use super::Verdict;
use crate::{exec::schedule_root, toolchain::CATALOG};
use kio_ci_scheduler::Work;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Workspace {
    dir: PathBuf,
    launcher: PathBuf,
    work: Work,
}

impl Workspace {
    fn open(root: &Path, relative: &str) -> Result<Self, String> {
        Ok(Self {
            dir: root.join(relative),
            launcher: crate::checks::launcher::path()?,
            work: Work::acquire(&schedule_root(root)?)?,
        })
    }

    // Hold one work permit for the sequence. The child acquires Cargo
    // and compiler permits only for the duration of the individual tool.
    fn tool(&self, tool: &str, args: &[&str]) -> Command {
        let mut child = Command::new(&self.launcher);
        child.current_dir(&self.dir).args(["exec", tool]).args(args);
        child
    }

    fn check(&self, cmd: Command) -> Result<Output, String> {
        let label = format!("{cmd:?}");
        let out = self.work.output(cmd).map_err(|e| format!("{label}: {e}"))?;
        Self::success(&label, out)
    }

    fn success(label: &str, out: Output) -> Result<Output, String> {
        if !out.status.success() {
            return Err(format!(
                "{label} failed ({})\n{}{}",
                out.status,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(out)
    }

    fn cargo(&self, args: &[&str]) -> Result<(), String> {
        self.check(self.tool("cargo", args))?;
        Ok(())
    }

    fn format(&self) -> Result<(), String> {
        self.cargo(&["fmt", "--check"])
    }

    fn lint(&self, options: &[&str]) -> Result<(), String> {
        let mut cmd = self.tool("cargo", &["clippy"]);
        cmd.args(options)
            .args(["--all-targets", "--", "-D", "warnings"]);
        self.check(cmd)?;
        Ok(())
    }

    fn tests(&self, options: &[&str]) -> Result<(), String> {
        let mut cmd = self.tool("cargo", &["test"]);
        cmd.args(options);
        self.check(cmd)?;
        Ok(())
    }
}

pub(super) fn ordinary(root: &Path, dir: &str, options: &[&str]) -> Verdict {
    let workspace = Workspace::open(root, dir)?;
    workspace.format()?;
    workspace.lint(options)?;
    workspace.tests(options)?;
    Ok(format!("{dir}: formatting, Clippy and tests"))
}

pub(super) fn repl(root: &Path) -> Verdict {
    let workspace = Workspace::open(root, "kio-repl-wasm")?;
    workspace.format()?;
    workspace.lint(&["--locked"])?;
    workspace.tests(&["--locked"])?;
    workspace.cargo(&["build", "--locked", "--target", "wasm32-unknown-unknown"])?;
    workspace.check(workspace.tool("wasm-pack", &["test", "--node", ".", "--lib"]))?;
    Ok("formatting, Clippy, native tests, wasm32 build and Node tests".into())
}

fn runner_features() -> impl Iterator<Item = &'static str> {
    CATALOG.hosts().map(|h| h.name).chain(["dyn-load-prime"])
}

pub(super) fn runners(root: &Path) -> Verdict {
    let workspace = Workspace::open(root, "ci/infra/kio-test-runner-rs")?;
    workspace.format()?;
    // Combining features can mask missing dependencies and make private
    // helpers appear unused in a runner that never enables them.
    for feature in runner_features() {
        workspace.lint(&["--no-default-features", "--features", feature])?;
    }
    for feature in runner_features().filter(|&feature| feature != "python") {
        workspace.tests(&["--no-default-features", "--features", feature])?;
    }
    Ok("formatting and Clippy for all runners, isolated tests except Python".into())
}

// These tests execute a generated Python client. Keep them selectable
// independently so checking another runner does not need an interpreter.
pub(super) fn python_runner(root: &Path, env: &crate::toolchain::Environment) -> Verdict {
    let workspace = Workspace::open(root, "ci/infra/kio-test-runner-rs")?;
    let mut tests = workspace.tool(
        "cargo",
        &["test", "--no-default-features", "--features", "python"],
    );
    env.apply(&mut tests);
    workspace.check(tests)?;
    Ok("Python runner tests including the generated client".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn each_runner_binary_has_its_own_check() {
        let manifest = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("infra/kio-test-runner-rs/Cargo.toml"),
        )
        .unwrap();
        let doc = toml::from_str::<toml::Value>(&manifest).unwrap();
        let mut pending = runner_features().collect::<BTreeSet<_>>();
        for bin in doc["bin"].as_array().unwrap() {
            let name = bin["name"]
                .as_str()
                .unwrap()
                .strip_prefix("kio-test-runner-")
                .unwrap();
            assert!(pending.remove(name), "{name}");
            assert_eq!(
                bin["required-features"].as_array().unwrap(),
                &[toml::Value::String(name.into())]
            );
        }
        assert!(pending.is_empty(), "{pending:?}");
    }
}
