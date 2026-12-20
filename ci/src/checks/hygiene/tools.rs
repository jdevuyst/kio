//! Retain copies from Cargo while the producer still owns the target directory.
use super::Workspace;
use crate::{compilers, exec::schedule_root, verify_release};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

struct CompilerBuild {
    requested: String,
    release: compilers::Features,
    test: compilers::Resolution,
    inputs: (String, String),
}

fn compiler_build(
    root: &Path,
    workspace: &Workspace,
    configure: &dyn Fn(&mut Command),
) -> Result<CompilerBuild, String> {
    let requested = compilers::test_features(&workspace.dir)?;
    let mut host = Command::new("rustc");
    configure(&mut host);
    host.current_dir(&workspace.dir)
        .args(["--print", "host-tuple"]);
    let triple = String::from_utf8(workspace.check(host)?.stdout).map_err(|e| e.to_string())?;
    let resolve = |args: &[&str]| {
        let mut cmd = workspace.tool(
            "cargo",
            &[
                "metadata",
                "--locked",
                "--format-version=1",
                "--filter-platform",
                triple.trim(),
            ],
        );
        configure(&mut cmd);
        cmd.args(args);
        compilers::resolved(&workspace.check(cmd)?.stdout)
    };
    let release = resolve(&["--manifest-path", "dist/Cargo.toml"])?;
    let test = resolve(&["--no-default-features", "--features", &requested])?;
    if release.package != test.package {
        return Err(format!(
            "distribution and test builds resolve different kio-lang packages: {} and {}",
            release.package, test.package
        ));
    }
    let release = release.features;
    compilers::compare_features(release.clone(), &test.features)?;
    let inputs = verify_release::inputs(root, &release, &test.features)?;
    Ok(CompilerBuild {
        requested,
        release,
        test,
        inputs,
    })
}

enum Product<'a> {
    DefaultCompiler,
    Compilers(&'a dyn Fn(&mut Command)),
    Generator,
    Runner(&'a str),
}

impl Product<'_> {
    fn workspace(&self) -> &'static str {
        match self {
            Self::DefaultCompiler | Self::Compilers(_) => "kio-rs",
            Self::Runner(_) => "ci/infra/kio-test-runner-rs",
            Self::Generator => "ci/infra/kio-gen-rs",
        }
    }

    fn target(&self) -> &'static str {
        match self {
            Self::Compilers(_) => crate::compilers::TARGET,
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
        let mut build = None;
        match self {
            Self::Generator => (),
            Self::DefaultCompiler => {
                cmd.args(["--bin", "kio"]);
            }
            Self::Compilers(configure) => {
                configure(&mut cmd);
                let plan = compiler_build(root, &workspace, *configure)?;
                cmd.args([
                    "--locked",
                    "--no-default-features",
                    "--features",
                    &plan.requested,
                    "--bin",
                    "kio",
                    "--bin",
                    "kio-prime",
                    "--message-format=json-render-diagnostics",
                    "--config",
                    "profile.dev.package.kio-lang.opt-level=2",
                    "--config",
                    "profile.dev.package.kio-lang.debug-assertions=true",
                    "--config",
                    "profile.dev.package.kio-lang.overflow-checks=true",
                    "--config",
                    "profile.dev.package.blake3.opt-level=2",
                ]);
                build = Some(plan);
            }
            Self::Runner(feature) => {
                cmd.args(["--no-default-features", "--features", feature]);
            }
        }
        let label = format!("{cmd:?}");
        workspace
            .work
            .retain_cargo_output(&schedule_root(root)?, cmd, |mut out| {
                // json-render-diagnostics sends errors to stderr. Keep the
                // artifact stream out of each consumer's failure report.
                if build.is_some() && !out.status.success() {
                    out.stdout.clear();
                }
                let debug = target.join("debug");
                let out = Workspace::success(&label, out)?;
                if let Some(plan) = build {
                    plan.test.check_artifacts(&out.stdout, &debug)?;
                    verify_release::record(
                        root,
                        &debug,
                        &plan.release,
                        &plan.test.features,
                        &plan.inputs,
                    )?;
                }
                collect(&debug)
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

pub(super) fn compilers(root: &Path, private: &Path) -> Result<[PathBuf; 2], String> {
    Product::Compilers(&|_| {}).build(root, private, |from| {
        Ok([
            retain(from, private, "kio")?,
            retain(from, private, "kio-prime")?,
        ])
    })
}

pub(crate) fn retain_prime(
    root: &Path,
    private: &Path,
    configure: impl Fn(&mut Command),
) -> Result<PathBuf, String> {
    Product::Compilers(&configure).build(root, private, |from| retain(from, private, "kio-prime"))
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
