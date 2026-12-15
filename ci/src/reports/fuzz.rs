//! Build separately so a failed compiler can never count as a fuzz finding.
use crate::{
    exec::schedule_root,
    toolchain::{Environment, verified::cargo_helper},
};
use kio_ci_scheduler::Work;
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
    time::Duration,
};

const HELP: &str = "Usage: kio-ci report run fuzz [--target=<name>] [--timeout=<seconds>]

Run libFuzzer on every lexer and parser target or select one with --target.
Each target gets 180 seconds by default. A single input gets at most three
seconds. A watchdog allows the budget, one input and two seconds for startup.";

struct Options {
    target: Option<String>,
    budget: u32,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn options(args: &[OsString]) -> Result<Option<Options>, String> {
    let mut opts = Options {
        target: None,
        budget: 180,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let text = arg.to_str().ok_or(HELP)?;
        if matches!(text, "-h" | "--help") {
            return Ok(None);
        }
        let (key, value) = text.split_once('=').unwrap_or_else(|| {
            (
                text,
                args.next().and_then(|v| v.to_str()).unwrap_or_default(),
            )
        });
        match key {
            "--target" if valid_name(value) => opts.target = Some(value.to_owned()),
            "--target" => return Err("--target requires a fuzz target name".into()),
            "--timeout" => {
                opts.budget = value
                    .parse()
                    .ok()
                    .filter(|v| *v > 0 && value.bytes().all(|b| b.is_ascii_digit()))
                    .ok_or("--timeout requires positive seconds")?
            }
            _ => return Err(format!("unknown fuzz argument {text:?}\n{HELP}")),
        }
    }
    Ok(Some(opts))
}

pub(super) fn run(root: &Path, args: &[OsString]) -> Result<i32, String> {
    let Some(opts) = options(args)? else {
        println!("{HELP}");
        return Ok(0);
    };
    match campaign(root, opts) {
        Ok(()) => Ok(0),
        Err(error) => {
            eprintln!("fuzz report: {error}");
            Ok(1)
        }
    }
}

pub(crate) struct Targets {
    rust: Environment,
    names: Vec<String>,
    workspace: PathBuf,
    launcher: PathBuf,
}

impl Targets {
    fn cargo(&self, action: &str) -> Command {
        let mut command = Command::new(&self.launcher);
        self.rust.apply(&mut command);
        command
            .current_dir(&self.workspace)
            .args(["exec", "cargo", "fuzz", action]);
        command
    }
}

fn checked(work: &Work, command: Command) -> Result<String, String> {
    let out = work.output(command)?;
    if !out.status.success() {
        return Err(format!(
            "{}: {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

pub(crate) fn list(root: &Path, work: &Work) -> Result<Targets, String> {
    let mut rust = cargo_helper(root, "cargo-fuzz")?;
    rust.variables.insert("RUSTC_BOOTSTRAP".into(), None);
    let mut targets = Targets {
        workspace: root.join("kio-rs"),
        launcher: env::current_exe().map_err(|e| e.to_string())?,
        names: vec![],
        rust,
    };
    let names = checked(work, targets.cargo("list"))?;
    for name in names.split_whitespace() {
        if !valid_name(name) || targets.names.iter().any(|n| n == name) {
            return Err(format!("invalid or duplicate fuzz target {name:?}"));
        }
        targets.names.push(name.to_owned());
    }
    if targets.names.is_empty() {
        return Err("the fuzz package declares no targets".into());
    }
    Ok(targets)
}

fn campaign(root: &Path, opts: Options) -> Result<(), String> {
    let work = Work::acquire(&schedule_root(root)?)?;
    let mut targets = list(root, &work)?;
    let mut rustc = targets.rust.command();
    rustc.arg("-vV");
    let version = checked(&work, rustc)?;
    let host = version
        .lines()
        .find_map(|s| s.strip_prefix("host: "))
        .filter(|host| valid_name(host))
        .ok_or("missing Rust host triple")?;
    let dir = targets.workspace.join(
        env::var_os("CARGO_TARGET_DIR")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "fuzz/target".into()),
    );
    let mut build = targets.cargo("build");
    build
        .args(["--sanitizer", "none", "--target", host, "--target-dir"])
        .arg(&dir);
    if let Some(name) = opts.target {
        if !targets.names.contains(&name) {
            return Err(format!("unknown fuzz target {name:?}"));
        }
        build.arg(&name);
        targets.names = vec![name];
    }
    eprintln!(
        "Building fuzz targets for {host}: {}",
        targets.names.join(", ")
    );
    work.children().prepare(&mut build)?;
    let status = build
        .status()
        .map_err(|e| format!("starting cargo fuzz build: {e}"))?;
    if !status.success() {
        return Err(format!("cargo fuzz build failed ({status})"));
    }
    let release = dir.join(host).join("release");
    let evidence = crate::scratch::new_report(root, "fuzz")?;
    for name in targets.names {
        let mut cmd = Command::new(release.join(format!("{name}{}", env::consts::EXE_SUFFIX)));
        targets.rust.apply(&mut cmd);
        work.children().prepare(&mut cmd)?;
        run_target(
            &targets.workspace.join("fuzz"),
            &evidence,
            &name,
            opts.budget,
            cmd,
            watchdog,
        )
        .map_err(|e| format!("fuzz/{name}: {e}"))?;
    }
    match fs::remove_dir(&evidence) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
        Err(e) => Err(format!("retiring {}: {e}", evidence.display())),
    }
}

fn watchdog(command: Command, seconds: u64) -> io::Result<ExitStatus> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let mut child = tokio::process::Command::from(command)
            .kill_on_drop(true)
            .spawn()?;
        match tokio::time::timeout(Duration::from_secs(seconds), child.wait()).await {
            Ok(status) => status,
            Err(_) => {
                child.kill().await?;
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("watchdog stopped an incomplete run after {seconds}s"),
                ))
            }
        }
    })
}

fn run_target(
    root: &Path,
    evidence: &Path,
    name: &str,
    budget: u32,
    mut cmd: Command,
    launch: impl FnOnce(Command, u64) -> io::Result<ExitStatus>,
) -> io::Result<()> {
    let corpus = root.join("corpus").join(name);
    let run = evidence.join(name);
    fs::create_dir_all(&corpus)?;
    fs::create_dir(&run)?;
    let mut prefix = OsString::from("-artifact_prefix=");
    prefix.push(&run);
    prefix.push(std::path::MAIN_SEPARATOR_STR);
    let per_input = budget.min(3);
    let deadline = u64::from(budget) + u64::from(per_input) + 2;
    cmd.arg(corpus)
        .arg(prefix)
        .arg(format!("-max_total_time={budget}"))
        .arg(format!("-timeout={per_input}"));
    println!("\n---- fuzz target: {name} (budget {budget}s, watchdog {deadline}s) ----");
    let result = launch(cmd, deadline);
    // Only an empty directory may be reclaimed, even on a watchdog failure.
    let entries = fs::read_dir(&run)?.collect::<io::Result<Vec<_>>>()?;
    if entries.is_empty() {
        fs::remove_dir(&run)?;
    } else {
        println!("fuzz/{name}: retained artifacts in {}", run.display());
    }
    let status = result?;
    if status.success() && entries.is_empty() {
        println!("fuzz/{name}: no findings within budget");
        return Ok(());
    }
    let mut files = Vec::new();
    for entry in entries {
        if entry.file_type()?.is_file() {
            files.push(entry.path());
        }
    }
    files.sort();
    let mut found = false;
    for path in files {
        if let Some(kind) = finding(status.code(), &path) {
            println!("fuzz/{name}: {kind} finding: {}", path.display());
            found = true;
        }
    }
    if !found {
        return Err(io::Error::other(format!(
            "unexpected libFuzzer exit {status}"
        )));
    }
    Ok(())
}

fn finding(code: Option<i32>, path: &Path) -> Option<&'static str> {
    let kind = match code? {
        70 => "timeout",
        71 => "oom",
        77 => "crash",
        _ => return None,
    };
    let filename = path.file_name()?.to_string_lossy();
    filename
        .strip_prefix(kind)?
        .starts_with('-')
        .then_some(kind)
}

pub(crate) fn self_test() -> Result<(), String> {
    for (status, file, expected) in [
        (77, "crash-control", Some("crash")),
        (70, "timeout-control", Some("timeout")),
        (71, "oom-control", Some("oom")),
        (1, "crash-control", None),
        (0, "crash-control", None),
        (77, "timeout-control", None),
    ] {
        if finding(Some(status), Path::new(file)) != expected {
            return Err(format!(
                "incorrect classification of {file} after exit {status}"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
