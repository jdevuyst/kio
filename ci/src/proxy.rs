//! A script may launch Kio through another interpreter. Bind observation
//! to the compiler executable so all descendants use the same rules.
mod diagnostics;
mod equiv;
mod fixture;
mod guest;
mod host;
use crate::exec::schedule_root;
pub use host::{install_hosts, install_runner};
use kio_ci_scheduler::Standalone;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Bind a compiler name to its resolved tool for the lifetime of a run.
/// The working directory of the script can change between invocations.
pub fn install(
    dir: &Path,
    launcher: &Path,
    root: &Path,
    compiler: &Path,
    prime: bool,
) -> Result<PathBuf, String> {
    let name = if prime { "kio-prime" } else { "kio" };
    install_as(dir, launcher, root, Some(compiler), name)
}

pub(crate) struct CaseTools {
    pub compiler: PathBuf,
    pub encoder: PathBuf,
    pub case_tool: PathBuf,
}

impl CaseTools {
    pub fn install(
        dir: &Path,
        launcher: &Path,
        root: &Path,
        compiler: &Path,
        prime: bool,
        companion: Option<&Path>,
    ) -> Result<Self, String> {
        // A missing companion must shadow unrelated installations on PATH.
        // Only a script invoking it requires the second executable.
        if !prime {
            install_as(dir, launcher, root, companion, "kio-prime")?;
        }
        let compiler = install(dir, launcher, root, compiler, prime)?;
        // Finish installing every private tool before a case can spawn a child.
        let link = |name: &str| {
            let path = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            fs::hard_link(&compiler, &path)
                .or_else(|_| fs::copy(&compiler, &path).map(|_| ()))
                .map_err(|e| format!("installing {}: {e}", path.display()))?;
            Ok::<_, String>(path)
        };
        let encoder = link(guest::NAME)?;
        let case_tool = link(fixture::NAME)?;
        Ok(Self {
            compiler,
            encoder,
            case_tool,
        })
    }
}

fn install_as(
    dir: &Path,
    launcher: &Path,
    root: &Path,
    compiler: Option<&Path>,
    name: &str,
) -> Result<PathBuf, String> {
    let dest = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
    if compiler == Some(dest.as_path()) || launcher == dest {
        return Err(format!("compiler proxy would overwrite {}", dest.display()));
    }
    fn absolute(path: &Path) -> Result<&str, String> {
        path.to_str()
            .filter(|_| path.is_absolute())
            .ok_or_else(|| format!("expected absolute Unicode path: {}", path.display()))
    }
    let config = (absolute(root)?, compiler.map(absolute).transpose()?);
    let data = serde_json::to_vec(&config).map_err(|e| e.to_string())?;
    // Link only within our private directory. Never expose the live
    // build artifact, or duplicate a full launcher for every host tool.
    if dest.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("duplicate compiler proxy {}", dest.display()));
    }
    let snapshot = dir.join(".launcher");
    fs::create_dir_all(dir)
        .and_then(|()| {
            if snapshot.try_exists()? {
                Ok(())
            } else {
                fs::copy(launcher, &snapshot).map(|_| ())
            }
        })
        .and_then(|()| fs::write(dest.with_extension("json"), data))
        .and_then(|()| {
            fs::hard_link(&snapshot, &dest).or_else(|_| fs::copy(&snapshot, &dest).map(|_| ()))
        })
        .map_err(|e| format!("installing {}: {e}", dest.display()))?;
    Ok(dest)
}

fn option(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

fn words(args: &[OsString]) -> (&OsStr, &OsStr) {
    let mut words = args
        .iter()
        .map(OsString::as_os_str)
        .filter(|arg| *arg != "--no-cache");
    (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
    )
}

fn admit(args: &[OsString]) -> bool {
    let (cmd, detail) = words(args);
    match cmd.to_str() {
        Some(
            "" | "-h" | "--help" | "-V" | "--version" | "fmt" | "cache" | "dep" | "init"
            | "completions",
        ) => false,
        Some("debug") => !matches!(
            detail.to_str(),
            Some("kio-prime-roundtrip-package" | "build-output-plan")
        ),
        _ => true,
    }
}

fn direct(mut command: Command) -> Result<i32, String> {
    let status = command.status().map_err(|e| e.to_string())?;
    if let Some(code) = status.code() {
        return Ok(code);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        Ok(128 + status.signal().unwrap_or(1))
    }
    #[cfg(not(unix))]
    Ok(1)
}

/// Only private copies of the launcher enter this path. The main launcher
/// parses its own argv independently, including top-level help flags.
pub fn dispatch() -> Result<Option<i32>, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let Some(name) = exe.file_stem().and_then(OsStr::to_str) else {
        return Ok(None);
    };
    if name == fixture::NAME {
        let mut args = env::args_os().skip(1).peekable();
        if args.peek().is_some_and(|arg| arg == "compiler") {
            args.next();
            let program = args.next().ok_or("expected a compiler command")?;
            let root = PathBuf::from(env::var_os("KIO_TEST_ROOT").ok_or("missing KIO_TEST_ROOT")?);
            return crate::exec::Tool::Program(program)
                .run_compiler(&root, &args.collect::<Vec<_>>())
                .map(Some);
        }
        let args = args
            .map(|arg| arg.into_string().map_err(|_| "invalid case tool argument"))
            .collect::<Result<Vec<_>, _>>()?;
        fixture::run(&args)?;
        return Ok(Some(0));
    }
    if name == guest::NAME {
        return guest::run(&env::args_os().skip(1).collect::<Vec<_>>()).map(Some);
    }
    if !matches!(name, "kio" | "kio-prime" | "kio-runner") && !host::NAMES.contains(&name) {
        return Ok(None);
    }
    let config = exe.with_extension("json");
    let data = fs::read(&config).map_err(|e| format!("reading {}: {e}", config.display()))?;
    let (root, tool): (PathBuf, Option<PathBuf>) =
        serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", config.display()))?;
    let tool = tool.ok_or_else(|| {
        if name == "kio-prime" {
            "set KIO_PRIME_BIN or place kio-prime beside KIO_BIN".to_owned()
        } else {
            format!("missing tool in {}", config.display())
        }
    })?;
    if !root.is_absolute() || !tool.is_absolute() || tool == exe {
        return Err(format!("invalid compiler paths in {}", config.display()));
    }
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match name {
        "kio" | "kio-prime" => run(&root, &tool, &args),
        "kio-runner" => host::runner(&tool, &args),
        _ => host::invoke(&root, name, &tool, &args),
    }
    .map(Some)
}

fn run(root: &Path, tool: &Path, args: &[OsString]) -> Result<i32, String> {
    let mut cmd = Command::new(tool);
    cmd.args(args)
        .env_remove("KIO_CI_SCHEDULE_READINESS")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_SCOPE")
        .env_remove("KIO_DEBUG_CORPUS_WARNING_REPORT");
    if !admit(args) {
        return direct(cmd);
    }
    let op = words(args).0;
    let report = diagnostics::Report::start(op, args, &mut cmd)?;
    let dir = if env::var_os("KIO_CI_SCHEDULE").is_some_and(|v| v == "DISABLE") {
        PathBuf::new()
    } else {
        schedule_root(root)?
    };
    let status = Standalone::Compiler.run(&dir, cmd, [])?;
    let status = if let Some(report) = report {
        let Some(verified) = report.finish(status)? else {
            return Ok(1);
        };
        verified
    } else {
        status
    };
    if op == "test"
        && !args.iter().any(|a| a == "-h" || a == "--help")
        && let Some(scope) = option("KIO_TEST_EQUIV_SCOPE")
    {
        equiv::observe(&scope, status)?;
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_cheap_operations_bypass_admission() {
        for (expected, commands) in [
            (
                true,
                &[
                    "build js",
                    "check",
                    "test",
                    "doc check",
                    "unknown",
                    "debug unknown",
                    "debug --no-cache builtin-docs",
                ][..],
            ),
            (
                false,
                &[
                    "--help",
                    "--no-cache fmt -",
                    "cache",
                    "dep fetch",
                    "init",
                    "completions bash",
                    "debug --no-cache build-output-plan",
                    "debug kio-prime-roundtrip-package",
                ][..],
            ),
        ] {
            for cmd in commands {
                assert_eq!(
                    admit(
                        &cmd.split_whitespace()
                            .map(OsString::from)
                            .collect::<Vec<_>>()
                    ),
                    expected,
                    "{cmd}"
                );
            }
        }
    }
}
