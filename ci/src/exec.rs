//! Run a foreground tool in the caller's directory and environment.
//! The same repository-wide admission rules apply across worktrees.
use crate::toolchain::Environment;
use kio_ci_scheduler::Standalone;
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn schedule_root(repository: &Path) -> Result<PathBuf, String> {
    let root = match env::var_os("KIO_CI_SCHEDULE_DIR").filter(|s| !s.is_empty()) {
        Some(value) => {
            let root = PathBuf::from(value);
            std::fs::create_dir_all(&root).map_err(|e| {
                format!("cannot create scheduler directory {}: {e}", root.display())
            })?;
            root
        }
        None => crate::git::primary(repository)
            .and_then(|primary| crate::scratch::machine_directory(&primary, "scheduler"))
            .map_err(|e| format!("{e}. Set KIO_CI_SCHEDULE_DIR to a shared writable directory"))?,
    };
    root.canonicalize()
        .map_err(|e| format!("cannot open scheduler directory {}: {e}", root.display()))
}

#[path = "../infra/kio-test-runner-rs/src/shared/sccache.rs"]
mod sccache;

#[derive(Debug)]
pub enum Tool {
    Cargo,
    WasmPack,
    Kio,
    Program(OsString),
}

// Directly scheduled report plugins can launch Cargo themselves.
fn cargo_program(name: &std::ffi::OsStr) -> bool {
    std::iter::once("cargo")
        .chain(crate::toolchain::cargo_plugins())
        .any(|tool| {
            name == tool
                || cfg!(windows)
                    && (name.eq_ignore_ascii_case(tool)
                        || name.eq_ignore_ascii_case(format!("{tool}.exe")))
        })
}

impl Tool {
    fn admission(&self) -> Result<Standalone, String> {
        if matches!(self, Self::Cargo | Self::WasmPack | Self::Program(_))
            && let Some(value) = env::var_os("KIO_CI_SERIALIZE_CARGO").filter(|s| !s.is_empty())
        {
            if value != "1" {
                return Err("KIO_CI_SERIALIZE_CARGO must be 1 or unset".into());
            }
            return Ok(Standalone::SerializedCargo);
        }
        // An explicit environment uses the generic command form even
        // for Cargo. Look at the executable, never the command's arguments.
        let cargo = match self {
            Self::Cargo => true,
            Self::Program(program) => Path::new(program).file_name().is_some_and(cargo_program),
            _ => false,
        };
        Ok(if cargo {
            Standalone::Cargo
        } else {
            Standalone::Compiler
        })
    }

    fn wrappers(&self) -> impl Iterator<Item = OsString> {
        let cargo = [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CARGO_BUILD_RUSTC_WRAPPER",
            "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER",
        ];
        cargo
            .into_iter()
            .chain(matches!(self, Self::Kio).then_some("KIO_TEST_RUNNER_COMPILER_WRAPPER"))
            .filter_map(env::var_os)
    }

    pub fn run(
        self,
        repository: &Path,
        args: impl IntoIterator<Item = OsString>,
        environment: Option<&Environment>,
    ) -> Result<i32, String> {
        let admission = self.admission()?;
        self.launch(repository, args, environment, admission)
    }

    // A custom script already holds its work slot. Only its actual
    // compiler calls enter the compiler queue, including nested Cargo.
    pub(crate) fn run_compiler(self, repository: &Path, args: &[OsString]) -> Result<i32, String> {
        self.launch(repository, args.iter().cloned(), None, Standalone::Compiler)
    }

    fn launch(
        self,
        repository: &Path,
        args: impl IntoIterator<Item = OsString>,
        environment: Option<&Environment>,
        admission: Standalone,
    ) -> Result<i32, String> {
        let mut command = match &self {
            Self::Program(program) => Command::new(program),
            Self::Cargo => Command::new("cargo"),
            Self::WasmPack => crate::toolchain::local::wasm_pack()?,
            Self::Kio => Command::new(
                env::var_os("KIO_BIN")
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| "kio".into()),
            ),
        };
        if let Some(env) = environment {
            env.apply(&mut command);
        }
        command.args(args).env_remove("KIO_CI_SCHEDULE_READINESS");
        let mut probes = Vec::new();
        match env::var_os("KIO_CI_SCHEDULE_READINESS").as_deref() {
            Some(value) if value == "SKIP" => {}
            Some(value) if !value.is_empty() && value != "AUTO" => {
                return Err("KIO_CI_SCHEDULE_READINESS must be AUTO, SKIP or unset".into());
            }
            _ => {
                for wrapper in self.wrappers() {
                    let Some(mut probe) = sccache::probe(&wrapper, &mut command) else {
                        continue;
                    };
                    if let Some(env) = environment {
                        env.apply(&mut probe);
                    }
                    probes.push(probe);
                }
            }
        }
        let root = if env::var_os("KIO_CI_SCHEDULE").is_some_and(|v| v == "DISABLE") {
            PathBuf::new()
        } else {
            schedule_root(repository)?
        };
        admission.run(&root, command, probes)
    }
}

#[test]
fn direct_report_plugins_keep_cargo_admission() {
    for name in [
        "cargo",
        "cargo-fuzz",
        "cargo-mutants",
        "cargo-llvm-cov",
        "cargo-audit",
    ] {
        assert!(cargo_program(name.as_ref()));
        assert_eq!(cargo_program(format!("{name}.exe").as_ref()), cfg!(windows));
    }
    assert!(!cargo_program("llvm-cov".as_ref()));
    assert!(!cargo_program("cargo-unrelated".as_ref()));
}
