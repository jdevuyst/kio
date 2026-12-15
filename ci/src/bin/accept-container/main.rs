//! Exercise a published development image. Kept out of ordinary check
//! discovery so a test run cannot change a Docker host or promote an image.
mod hosted;
mod lifecycle;
use kio_ci::toolchain::{self, Environment};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "Usage: accept-container IMAGE@sha256:DIGEST REFRESH_COMMIT SERVER_ARCHIVE EDITOR_DIRECTORY OUTPUT_DIRECTORY CPUS MEMORY
Requires Linux, Docker, TMPDIR, and the pinned Node and devcontainer CLI.
Use a new absolute output path. The checkout and evidence are retained.";

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", command.get_program()).into());
    }
    Ok(())
}

fn read(command: &mut Command) -> Result<String> {
    let result = command.stderr(Stdio::inherit()).output()?;
    if !result.status.success() {
        return Err(format!("{:?} failed ({})", command.get_program(), result.status).into());
    }
    Ok(String::from_utf8(result.stdout)?.trim().to_owned())
}

fn path(p: &Path) -> Result<&str> {
    p.to_str()
        .ok_or_else(|| format!("expected a UTF-8 path: {}", p.display()).into())
}

struct Host {
    repo: PathBuf,
    tools: Environment,
}
impl Host {
    fn new() -> Result<Self> {
        let repo = toolchain::store::checkout(Path::new("."))?.canonicalize()?;
        let tools = toolchain::verified::devcontainer(&repo)?;
        Ok(Self { repo, tools })
    }
    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(name);
        self.tools.apply(&mut cmd);
        cmd.current_dir(&self.repo);
        cmd
    }
    fn driver(&self, mode: &str) -> Command {
        let mut cmd = self.command("node");
        cmd.arg(
            self.repo
                .join("ci/infra/devcontainer-acceptance/driver.cjs"),
        )
        .arg(mode);
        cmd
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--help"] || args == ["-h"] {
        println!("{USAGE}");
        return Ok(());
    }
    if !cfg!(target_os = "linux") {
        return Err("acceptance requires native Linux".into());
    }
    if args == ["--github-hosted"] {
        return hosted::accept();
    }
    if args == ["--prepare-editor"] {
        return hosted::prepare_editor();
    }
    if args.len() != 7 {
        return Err(USAGE.into());
    }
    let host = Host::new()?;
    run(host.driver("validate").args(&args))?;
    for tool in ["docker", "devcontainer", "git", "node", "tar", "ps"] {
        if !env::split_paths(&host.tools.search).any(|dir| dir.join(tool).is_file()) {
            return Err(format!("missing tool: {tool}").into());
        }
    }
    if !env::var_os("TMPDIR").is_some_and(|dir| Path::new(&dir).is_dir()) {
        return Err("set TMPDIR to an existing temporary root".into());
    }
    let [image, refresh, server, editor, output, cpus, memory] = args.as_slice() else {
        return Err(USAGE.into());
    };
    fs::create_dir(output)?;
    let out = fs::canonicalize(output)?;
    let session = lifecycle::Session::new(&host, path(&out)?)?;
    let mut result = session.exercise(image, refresh, server, editor, cpus, memory);
    if let Err(e) = session.cleanup() {
        eprintln!("container cleanup: {e}");
        result = result.and(Err(e));
    }
    result = result.and_then(|()| session.finish());
    fs::write(
        out.join("exit-status"),
        if result.is_ok() { "0\n" } else { "1\n" },
    )?;
    eprintln!(
        "devcontainer-acceptance: {}. Evidence in {}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        out.display()
    );
    result
}
