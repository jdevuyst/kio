//! Launch a separate editor for each initial server configuration.
//! Xvfb allocates its own display and signals readiness through stdout.
pub(super) mod lifecycle;
pub(super) mod resolver;
use super::{Verdict, hygiene::compiler::Snapshot};
use crate::exec::schedule_root;
use kio_ci_scheduler::Work;
use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn run(work: &Work, cmd: Command, build: bool) -> Result<Vec<u8>, String> {
    let label = format!("{cmd:?}");
    let result = if build {
        work.compiler_output(cmd)
    } else {
        work.output(cmd)
    };
    let out = result.map_err(|e| format!("{label}: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!(
            "{label} failed ({}): {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}
fn build_extension(work: &Work, dir: &Path, scripts: &[&str]) -> Result<(), String> {
    let command = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.current_dir(dir);
        cmd
    };
    for name in ["node", "tree-sitter"] {
        let mut cmd = command(name);
        cmd.arg("--version");
        run(work, cmd, false)?;
    }
    let install = if dir
        .join("package-lock.json")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        "ci"
    } else {
        "install"
    };

    let mut npm = command("npm");
    npm.args([install, "--no-fund", "--no-audit", "--silent"]);
    run(work, npm, false)?;
    for script in scripts {
        let mut npm = command("npm");
        npm.args(["run", script]);
        run(work, npm, true)?;
    }
    Ok(())
}

pub(super) fn editor(root: &Path, tools: &Snapshot) -> Verdict {
    let work = Work::acquire(&schedule_root(root)?)?;
    let dir = root.join("tools/vscode-kio");
    let command = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.current_dir(&dir);
        cmd
    };

    build_extension(&work, &dir, &["build", "build:test"])?;
    let node = || {
        let mut cmd = command("node");
        cmd.env("KIO_E2E_SERVER", &tools.full);
        cmd
    };
    let mut probe = node();
    probe
        .arg(root.join("ci/infra/devcontainer-acceptance/driver.cjs"))
        .arg("selftest")
        .arg(&tools.full);
    run(&work, probe, false)?;
    with_display(command("Xvfb"), &tools.directory(), |display, mode| {
        let mut cmd = node();
        cmd.env("DISPLAY", display)
            .env("VSCODE_KIO_E2E_MODE", mode)
            .arg("./test/out/runTest.js");
        run(&work, cmd, false).map(|_| ())
    })
}

struct Server(kio_ci_scheduler::Service);

impl Server {
    fn running(&mut self) -> Result<(), String> {
        match self
            .0
            .try_wait()
            .map_err(|e| format!("polling Xvfb: {e}"))?
        {
            None => Ok(()),
            Some(status) => Err(format!("Xvfb exited unexpectedly ({status})")),
        }
    }

    fn ready(&mut self, number: &Path) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.running()?;
            let text = fs::read_to_string(number).map_err(|e| format!("Xvfb display: {e}"))?;
            if let Some(n) = text.strip_suffix('\n') {
                let id = n
                    .parse::<u32>()
                    .map_err(|_| format!("invalid Xvfb display {n:?}"))?;
                return Ok(format!(":{id}"));
            }
            if Instant::now() >= deadline {
                return Err("Xvfb did not report a display in 10 seconds".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn with_display(
    mut server: Command,
    work: &Path,
    mut launch: impl FnMut(&str, &str) -> Result<(), String>,
) -> Verdict {
    let number = work.join("xvfb-display");
    let log = work.join("xvfb.log");
    let start = || -> io::Result<Server> {
        server
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1280x800x24",
                "-nolisten",
                "tcp",
            ])
            .stdin(Stdio::null())
            .stdout(fs::File::create_new(&number)?)
            .stderr(fs::File::create_new(&log)?);
        kio_ci_scheduler::Service::start(server).map(Server)
    };
    let mut server = start().map_err(|e| format!("starting Xvfb: {e}"))?;
    let mut check = || -> Verdict {
        let display = server.ready(&number)?;
        let mut errors = vec![];
        for mode in ["mock", "real", "stale"] {
            server.running()?;
            if let Err(e) = launch(&display, mode) {
                errors.push(format!("VS Code ({mode}): {e}"));
            }
        }
        server.running()?;
        if errors.is_empty() {
            Ok("VS Code mock, real and stale server launches".into())
        } else {
            Err(errors.join("\n"))
        }
    };
    check().map_err(|e| format!("{e}\n{}", fs::read_to_string(log).unwrap_or_default()))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::checks::artifact::Stage;

    #[test]
    fn failed_editor_is_reported_without_skipping_the_remaining_launches() {
        let stage =
            Stage::empty(std::env::temp_dir().join(format!("kio display {}", std::process::id())))
                .unwrap();
        let mut cmd = Command::new("sh");
        cmd.current_dir(&stage.0).args([
            "-c",
            r#"
            test "$*" = '-displayfd 1 -screen 0 1280x800x24 -nolisten tcp' || exit 2
            echo $$ > pid
            echo 187
            exec sleep 30
        "#,
            "server",
        ]);
        let mut modes = vec![];
        let failure = with_display(cmd, &stage.0, |display, mode| {
            assert_eq!(display, ":187");
            modes.push(mode.to_owned());
            if mode == "real" {
                Err("bad server".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(failure.contains("VS Code (real): bad server"), "{failure}");
        assert_eq!(modes, ["mock", "real", "stale"]);
        let pid = fs::read_to_string(stage.0.join("pid")).unwrap();
        assert!(
            !Command::new("kill")
                .args(["-0", pid.trim()])
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn reject_a_dead_display_before_starting_a_client() {
        let stage = Stage::empty(
            std::env::temp_dir().join(format!("kio dead display {}", std::process::id())),
        )
        .unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo 'display error' >&2; exit 19", "server"]);
        let error =
            with_display(cmd, &stage.0, |_, _| panic!("unexpected editor launch")).unwrap_err();
        assert!(
            error.contains("display error") && error.contains("19"),
            "{error}"
        );
    }
}
