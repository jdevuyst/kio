//! GitHub-hosted adapter. The workflow owns machine preparation. Run the
//! consumer with its own HOME, checkout and pins. Never forward runner secrets.
use super::{Result, path, read, run};
use crate::lifecycle::PHASES;
use std::{env, fs, path::Path, process::Command};

const CONSUMER_UID: &str = "1000";
const TASK: &str = "/home/kio-release-acceptance";
const REPO: &str = "/home/kio-release-acceptance/repo";
const RELEASE: &str = "ci/infra/release-container.cjs";

fn check_resources(disk: &str, cpus: &str, memory: &str) -> Result<()> {
    let free: u64 = disk
        .lines()
        .nth(1)
        .and_then(|s| s.split_whitespace().nth(3))
        .ok_or("missing free space")?
        .parse()?;
    if free < 50 * 1024 * 1024 {
        return Err("acceptance requires 50 GiB free disk".into());
    }
    if cpus.trim().parse::<u32>()? < 4 {
        return Err("acceptance requires 4 host CPUs".into());
    }
    let total = memory
        .lines()
        .find_map(|s| s.strip_prefix("MemTotal:"))
        .ok_or("missing MemTotal")?;
    let mut parts = total.split_whitespace();
    if parts.next().ok_or("missing memory size")?.parse::<u64>()? < 13 * 1024 * 1024
        || parts.next() != Some("kB")
    {
        return Err("acceptance requires 13 GiB host memory for a 12g container".into());
    }
    Ok(())
}

fn handoff(group: u32) -> Command {
    let mut cmd = Command::new("sudo");
    // A trailing colon asks chown to infer a login group from a name.
    // The numeric container UID can have a different primary GID on the host.
    let owner = format!("{CONSUMER_UID}:{group}");
    cmd.args(["-n", "chown", "-R", &owner, TASK]);
    cmd
}

fn as_owner(program: &str) -> Command {
    let mut cmd = Command::new("sudo");
    cmd.current_dir(REPO).args([
        "-n",
        "-u",
        &format!("#{CONSUMER_UID}"),
        "--",
        "env",
        "-i",
        "HOME=/home/kio-release-acceptance/home",
        "TMPDIR=/home/kio-release-acceptance/tmp",
        "PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        "KIO_TOOLCHAINS_ROOT=/home/kio-release-acceptance/repo/.toolchains",
        program,
    ]);
    cmd
}

fn consumer(refresh: &str) -> Result<()> {
    run(as_owner("../kio-ci").args([
        "toolchain",
        "install",
        "js",
        "--helpers=npm:@devcontainers/cli",
    ]))?;
    run(as_owner("../accept-container").args(["--prepare-editor"]))?;
    run(as_owner("../accept-container").args([
        &format!(
            "ghcr.io/jdevuyst/kio-devcontainer@{}",
            env::var("IMAGE_DIGEST")?
        ),
        refresh,
        &format!("{TASK}/server.tar.gz"),
        &format!("{TASK}/editor"),
        &format!("{TASK}/result"),
        "4",
        "12g",
    ]))
}

pub fn prepare_editor() -> Result<()> {
    if !cfg!(target_arch = "x86_64") || env::current_dir()? != Path::new(REPO) {
        return Err("editor setup requires the disposable Linux x64 acceptance workspace".into());
    }
    let host = super::Host::new()?;
    for program in ["node", "devcontainer"] {
        run(host.command(program).arg("--version"))?;
    }
    for dir in ["tools/vscode-kio", "tools/highlight-agreement-js"] {
        run(host
            .command("npm")
            .args(["--prefix", dir, "ci", "--no-fund", "--no-audit"]))?;
    }
    let editor = Path::new(TASK).join("editor");
    fs::create_dir(&editor)?;
    let download = |url: &str, file: &str| {
        run(host.command("curl").args([
            "--fail",
            "--location",
            "--proto",
            "=https",
            "--tlsv1.2",
            url,
            "--output",
            file,
        ]))
    };
    download(
        "https://update.code.visualstudio.com/latest/linux-x64/stable",
        "../editor.tar.gz",
    )?;
    run(host.command("tar").args([
        "xzf",
        "../editor.tar.gz",
        "-C",
        path(&editor)?,
        "--strip-components=1",
    ]))?;
    let product: serde_json::Value =
        serde_json::from_slice(&fs::read(editor.join("resources/app/product.json"))?)?;
    let commit = product["commit"]
        .as_str()
        .filter(|s| s.len() == 40 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')))
        .ok_or("official editor commit missing")?;
    download(
        &format!("https://update.code.visualstudio.com/commit:{commit}/server-linux-x64/stable"),
        "../server.tar.gz",
    )
}

fn collect(result: &Path, evidence: &Path) -> Result<()> {
    for name in PHASES.map(|p| format!("{p}.log")).into_iter().chain(
        [
            "phases.jsonl",
            "exit-status",
            "resources-final-raw.log",
            "cleanup.log",
        ]
        .map(String::from),
    ) {
        let source = result.join(&name);
        if source.try_exists()? {
            if !source.symlink_metadata()?.is_file() {
                return Err(format!("expected a regular evidence file: {name}").into());
            }
            fs::copy(source, evidence.join(name))?;
        }
    }
    Ok(())
}

pub fn accept() -> Result<()> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64"))
        || [
            ("GITHUB_ACTIONS", "true"),
            ("RUNNER_ENVIRONMENT", "github-hosted"),
            ("RUNNER_OS", "Linux"),
            ("RUNNER_ARCH", "X64"),
        ]
        .iter()
        .any(|(key, value)| env::var(key).as_deref() != Ok(*value))
    {
        return Err("requires a disposable GitHub-hosted Linux x64 runner".into());
    }
    let evidence = Path::new(&env::var("RUNNER_TEMP")?).join("kio-container-evidence");
    check_resources(
        &read(Command::new("df").args(["-Pk", "/"]))?,
        &read(Command::new("getconf").arg("_NPROCESSORS_ONLN"))?,
        &fs::read_to_string("/proc/meminfo")?,
    )?;
    let refresh = read(Command::new("node").args([RELEASE, "refresh"]))?;
    let source = read(Command::new("git").args(["rev-parse", "HEAD"]))?;
    run(Command::new("git").args(["clone", "--no-hardlinks", ".", REPO]))?;
    run(Command::new("git").args(["-C", REPO, "checkout", "--detach", &source]))?;
    let binary = env::current_exe()?;
    fs::copy(
        binary.with_file_name("kio-ci"),
        Path::new(TASK).join("kio-ci"),
    )?;
    fs::copy(binary, Path::new(TASK).join("accept-container"))?;
    let group = read(Command::new("id").args(["-g", CONSUMER_UID]))?.parse()?;
    run(&mut handoff(group))?;
    let status = consumer(&refresh);
    let result = Path::new(TASK).join("result");
    let copied = collect(&result, &evidence);
    let disk = read(Command::new("df").args(["-h", "/"]))?;
    fs::write(evidence.join("disk-final.log"), disk)?;
    status?;
    copied?;
    let receipt = read(
        Command::new("node")
            .args([RELEASE, "receipt"])
            .arg(result.join("receipt.json")),
    )?;
    fs::write(evidence.join("receipt.json"), format!("{receipt}\n"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn minimum_host_resources_are_independent() {
        let disk = "header\nroot 0 0 52428800 0 /";
        let memory = "MemTotal: 13631488 kB";
        check_resources(disk, "4", memory).unwrap();
        assert!(check_resources("header\nroot 0 0 52428799 0 /", "4", memory).is_err());
        assert!(check_resources(disk, "3", memory).is_err());
        assert!(check_resources(disk, "4", "MemTotal: 13631487 kB").is_err());
        assert!(check_resources(disk, "4", "").is_err());
    }

    #[test]
    fn handoff_uses_the_consumers_actual_primary_group() {
        for group in [1000, 1201] {
            let command = handoff(group);
            let args = command.get_args().collect::<Vec<_>>();
            assert_eq!(command.get_program(), "sudo");
            assert_eq!(args, ["-n", "chown", "-R", &format!("1000:{group}"), TASK]);
        }
    }

    #[test]
    fn restricted_consumer_uses_a_clean_environment() {
        let cmd = as_owner("../kio-ci");
        let args = cmd
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect::<Vec<_>>();
        assert!(args.starts_with(&["-n", "-u", "#1000", "--", "env", "-i"]));
        assert_eq!(cmd.get_current_dir(), Some(Path::new(REPO)));
        assert_eq!(
            args[6..args.len() - 1]
                .iter()
                .map(|s| s.split_once('=').unwrap().0)
                .collect::<Vec<_>>(),
            ["HOME", "TMPDIR", "PATH", "KIO_TOOLCHAINS_ROOT"]
        );
    }
}
