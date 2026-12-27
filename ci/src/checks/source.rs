//! Validate the original package once even when several host jobs consume
//! it. Failed preparation stops builds. A failed source assertion has its
//! own verdict and does not erase independent program results.
mod dependencies;
mod files;
pub(super) mod update;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Check,
    Update,
}

pub(super) use dependencies::{dependency_trees, local_path};
pub(super) mod prime;
use super::{cases::Run, warnings::Unit};
use kio_ci_scheduler::Work;
use std::{fs, path::Path, process::Command, sync::OnceLock};

fn exempt(case: &Path) -> bool {
    case.join("SKIP_DEP_MATERIALIZED").is_file()
        || case.join("workdir/SKIP_DEP_MATERIALIZED").is_file()
}

pub(super) fn check_dependencies(work: &Work, compiler: &Path, case: &Path) -> Result<(), String> {
    let workdir = case.join("workdir");
    if !exempt(case) && workdir.try_exists().map_err(|e| e.to_string())? {
        dependencies::check(work, compiler, &workdir)?;
    }
    Ok(())
}

enum Dependencies {
    SelfContained,
    Verify,
    Exempt,
}

enum Formatting {
    NoWorkdir,
    Exempt,
    Check,
    ParseError,
}

pub(super) struct Sources {
    pub warnings: Unit,
    fetch: bool,
    format: Formatting,
    // Emission scripts own the build. Only language cases use the
    // shared package checks, including the direct Prime marker.
    package: Option<Dependencies>,
    result: OnceLock<Report>,
}

pub(super) struct Report {
    pub ready: Result<(), String>,
    pub assertions: Result<(), String>,
}

impl Sources {
    pub fn plan(
        entry: &crate::corpus::Entry<'_>,
        ordinal: usize,
        hosts: usize,
        suite: super::Suite,
    ) -> Result<Self, String> {
        let case = entry.dir;
        let client = suite == super::Suite::Emissions;
        let contributed = suite == super::Suite::Contrib;
        let golden = suite.golden();
        let has_workdir = case.join("workdir").is_dir();
        Ok(Self {
            warnings: if client || ((golden || contributed) && case.join("run.sh").is_file()) {
                Unit::for_scripts(case, ordinal, hosts)
            } else {
                Unit::new(case, ordinal, hosts)
            },
            fetch: !golden && !client && !contributed && needs_fetch(&case.join("workdir"))?,
            package: if client || (golden && !has_workdir) {
                None
            } else if contributed {
                Some(Dependencies::SelfContained)
            } else if exempt(case) {
                Some(Dependencies::Exempt)
            } else {
                Some(Dependencies::Verify)
            },
            format: if !has_workdir {
                Formatting::NoWorkdir
            } else if case.join("SKIP_KIO_FMT_CHECK").is_file() {
                Formatting::Exempt
            } else if entry.compiler_failure() == Some(11) {
                Formatting::ParseError
            } else {
                Formatting::Check
            },
            result: OnceLock::new(),
        })
    }

    pub fn describe(&self, compiler: super::cases::Compiler) -> String {
        let mut format = format!("{} fmt --check workdir", compiler.name());
        let mut steps = vec![];
        if self.fetch {
            steps.push("kio dep fetch");
        }
        match self.format {
            Formatting::NoWorkdir => (),
            Formatting::Check => steps.push(&format),
            Formatting::ParseError => {
                format.push_str(" (one file at a time, parse errors expected)");
                steps.push(&format);
            }
            Formatting::Exempt => steps.push("SKIP_KIO_FMT_CHECK"),
        }
        if let Some(dependencies) = &self.package {
            match dependencies {
                Dependencies::Verify => steps.push("check dependency trees"),
                Dependencies::Exempt => steps.push("SKIP_DEP_MATERIALIZED"),
                Dependencies::SelfContained => (),
            }
            steps.push("check IS_KIO_PRIME");
        }
        if self.warnings.source_only() {
            steps.push("check compiler warnings");
        }
        steps.join(" then ")
    }

    pub fn check(&self, work: &Work, run: &Run, dir: &Path) -> &Report {
        let compiler = &run.compiler;
        self.result.get_or_init(|| {
            let ready = if self.fetch {
                fetch(work, compiler, dir)
            } else {
                Ok(())
            };
            let mut errors = Vec::new();
            if ready.is_ok() {
                if let Err(error) = self.format.run(
                    work,
                    compiler,
                    dir.parent().expect("case workdir"),
                    Mode::Check,
                ) {
                    errors.push(error);
                }
                if matches!(self.package, Some(Dependencies::Verify))
                    && let Err(error) = dependencies::check(work, compiler, dir)
                {
                    errors.push(error);
                }
                if self.package.is_some()
                    && let Err(error) = prime::tracked(work, dir, Mode::Check)
                {
                    errors.push(error);
                }
                if self.warnings.source_only()
                    && let Err(error) = self.warnings.finish(work, run)
                {
                    errors.push(error);
                }
            }
            let assertions = if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("\n"))
            };
            Report { ready, assertions }
        })
    }
}

pub(super) fn command(compiler: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(compiler);
    cmd.current_dir(dir)
        .env_remove("KIO_TARGET")
        .env_remove("KIO_RUNNER")
        .env_remove("KIO_CI_SCHEDULE_READINESS")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_SCOPE");
    cmd
}

fn fetch(work: &Work, compiler: &Path, dir: &Path) -> Result<(), String> {
    let mut cmd = command(compiler, dir);
    cmd.args(["dep", "fetch"]);
    let output = work.output(cmd)?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "kio dep fetch in {} failed ({})\n{}{}",
        dir.display(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

impl Formatting {
    fn run(&self, work: &Work, compiler: &Path, case: &Path, mode: Mode) -> Result<(), String> {
        match self {
            Self::NoWorkdir | Self::Exempt => Ok(()),
            Self::Check => format_source(work, compiler, case, mode, Path::new("workdir"), false),
            Self::ParseError => {
                // The formatter stops reporting at the first syntax error. Check
                // these fixtures one file at a time so siblings still count.
                for path in files::collect(&case.join("workdir"), files::Purpose::Format)? {
                    let relative = path.strip_prefix(case).expect("source under case");
                    format_source(work, compiler, case, mode, relative, true)?;
                }
                Ok(())
            }
        }
    }
}

fn format_source(
    work: &Work,
    compiler: &Path,
    case: &Path,
    mode: Mode,
    path: &Path,
    allow_parse_error: bool,
) -> Result<(), String> {
    let mut cmd = command(compiler, case);
    cmd.arg("fmt");
    if mode == Mode::Check {
        cmd.arg("--check");
    }
    cmd.arg(path);
    let output = work.compiler_output(cmd)?;
    match output.status.code() {
        Some(11) if allow_parse_error => Ok(()),
        Some(0) if mode == Mode::Update => {
            println!("formatted {}", case.display());
            Ok(())
        }
        Some(0) => Ok(()),
        _ if mode == Mode::Update => Err(format!(
            "kio fmt {} failed in {} ({})\n{}{}",
            path.display(),
            case.display(),
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )),
        Some(60) if output.stdout.is_empty() && output.stderr.is_empty() => {
            Err("kio fmt --check exited 60 with no dirty paths reported".into())
        }
        _ => {
            let hint = if output.status.code() == Some(60) {
                format!(" Run kio fmt {} in the case directory.", path.display())
            } else {
                String::new()
            };
            Err(format!(
                "kio fmt --check {} failed ({}){hint}\n{}{}",
                path.display(),
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ))
        }
    }
}

pub(super) fn needs_fetch(dir: &Path) -> Result<bool, String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        let bytes = name.as_encoded_bytes();
        if !bytes.starts_with(b".") && bytes.ends_with(b".dep.kio") {
            return Ok(true);
        }
    }
    Ok(false)
}
