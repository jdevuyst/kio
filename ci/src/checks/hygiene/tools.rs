//! Retain copies from Cargo while the producer still owns the target directory.
use super::Workspace;
use crate::exec::schedule_root;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

enum Product<'a> {
    DefaultCompiler,
    Full,
    Reduced,
    Generator,
    Runner(&'a str),
}

impl Product<'_> {
    fn workspace(&self) -> &'static str {
        match self {
            Self::DefaultCompiler | Self::Full | Self::Reduced => "kio-rs",
            Self::Runner(_) => "ci/infra/kio-test-runner-rs",
            Self::Generator => "ci/infra/kio-gen-rs",
        }
    }

    fn target(&self) -> &'static str {
        match self {
            Self::Full => "target/kio-corpus-tools/kio-lsp-cli",
            Self::Reduced => "target/kio-corpus-tools/kio-prime",
            Self::DefaultCompiler | Self::Runner(_) | Self::Generator => "target",
        }
    }

    fn build<T>(
        &self,
        root: &Path,
        private: &Path,
        collect: impl FnOnce(&Path) -> Result<T, String>,
    ) -> Result<T, String> {
        let workspace = Workspace::open(root, self.workspace())?;
        let target = if env::var_os("KIO_CI_SCHEDULE").is_some_and(|s| s == "DISABLE") {
            private.join(self.workspace()).join(self.target())
        } else {
            workspace.dir.join(self.target())
        };
        let mut cmd = workspace.tool("cargo", &["build", "--target-dir"]);
        cmd.arg(&target);
        match self {
            Self::Generator => &mut cmd,
            Self::DefaultCompiler => cmd.args(["--bin", "kio"]),
            Self::Full => cmd.args(["--all-features", "--bins"]),
            Self::Reduced => cmd.args([
                "--no-default-features",
                "--features",
                "prime,cli,parallel",
                "--bin",
                "kio-prime",
            ]),
            Self::Runner(feature) => cmd.args(["--no-default-features", "--features", feature]),
        };
        if matches!(self, Self::Full | Self::Reduced) {
            cmd.args([
                "--config",
                "profile.dev.package.kio-lang.opt-level=2",
                "--config",
                "profile.dev.package.kio-lang.debug-assertions=true",
                "--config",
                "profile.dev.package.kio-lang.overflow-checks=true",
                "--config",
                "profile.dev.package.blake3.opt-level=2",
            ]);
        }
        let label = format!("{cmd:?}");
        workspace
            .work
            .retain_cargo_output(&schedule_root(root)?, cmd, |out| {
                Workspace::success(&label, out)?;
                collect(&target.join("debug"))
            })
    }
}

fn retain(from: &Path, private: &Path, name: &str) -> Result<PathBuf, String> {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    let source = from.join(&file);
    let dest = private.join(&file);
    fs::copy(&source, &dest).map_err(|e| format!("retaining {}: {e}", source.display()))?;
    // Scheduling history identifies tool versions by size and mtime.
    // A private copy should not look like a new tool on each run.
    if let Ok(modified) = fs::metadata(&source).and_then(|m| m.modified()) {
        fs::File::options()
            .write(true)
            .open(&dest)
            .and_then(|f| f.set_modified(modified))
            .map_err(|e| format!("retaining timestamp for {file}: {e}"))?;
    }
    Ok(dest)
}

pub(super) fn default_compiler(root: &Path, private: &Path) -> Result<PathBuf, String> {
    Product::DefaultCompiler.build(root, private, |from| retain(from, private, "kio"))
}

pub(super) fn full(root: &Path, private: &Path) -> Result<[PathBuf; 2], String> {
    Product::Full.build(root, private, |from| {
        Ok([
            retain(from, private, "kio")?,
            retain(from, private, "kio-prime")?,
        ])
    })
}

pub(in crate::checks) fn reduced(root: &Path, private: &Path) -> Result<PathBuf, String> {
    Product::Reduced.build(root, private, |from| retain(from, private, "kio-prime"))
}

pub(in crate::checks) fn generator(root: &Path, private: &Path) -> Result<PathBuf, String> {
    Product::Generator.build(root, private, |from| retain(from, private, "kio-gen"))
}

pub(in crate::checks) fn runner(
    root: &Path,
    private: &Path,
    host: &str,
) -> Result<PathBuf, String> {
    Product::Runner(host).build(root, private, |from| {
        retain(from, private, &format!("kio-test-runner-{host}"))
    })
}
