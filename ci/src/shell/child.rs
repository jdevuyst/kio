//! Brush resolves arguments and redirections. Each external command
//! inherits the work slot and runs in an owned process group or Job.
use brush_core::{
    extensions::ProcessLauncher,
    openfiles::OpenFile,
    processes::{ChildProcess, LaunchRequest},
};
use kio_ci_scheduler::{Work, WorkChildren};
use std::{
    io,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
pub(super) struct Launcher {
    children: WorkChildren,
    last_failure: Arc<Mutex<Option<String>>>,
    #[cfg(unix)]
    groups: Arc<Mutex<Vec<nix::unistd::Pid>>>,
}

impl Launcher {
    pub fn new(work: &Work) -> Self {
        Self {
            children: work.children().clone(),
            ..Default::default()
        }
    }

    pub fn take_failure(&self) -> Option<String> {
        self.last_failure
            .lock()
            .expect("case failure poisoned")
            .take()
    }

    #[cfg(unix)]
    pub fn drain(&self) -> Result<(), String> {
        use nix::{errno::Errno, sys::signal::killpg};
        use std::time::{Duration, Instant};
        let start = Instant::now();
        loop {
            let mut groups = self.groups.lock().expect("case child list poisoned");
            // After the leader has been reaped a numeric group ID can be
            // reused. Check for surviving descendants without signalling it.
            groups.retain(|id| !matches!(killpg(*id, None), Err(Errno::ESRCH)));
            if groups.is_empty() {
                return Ok(());
            }
            if start.elapsed() >= Duration::from_secs(5) {
                return Err(format!("script process groups still active: {groups:?}"));
            }
            drop(groups);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    pub fn drain(&self) -> Result<(), String> {
        // script_status waits for every process in the Job. Runtime
        // shutdown joins its blocking tasks before this point.
        Ok(())
    }
}

fn stream(file: Option<OpenFile>) -> io::Result<Stdio> {
    match file {
        None => Ok(Stdio::null()),
        Some(OpenFile::File(file)) => Ok(file.try_clone()?.into()),
        Some(OpenFile::PipeReader(reader)) => Ok(reader.try_clone()?.into()),
        Some(OpenFile::PipeWriter(writer)) => Ok(writer.try_clone()?.into()),
        _ => Err(io::Error::other("unsupported script stream")),
    }
}

impl ProcessLauncher for Launcher {
    fn spawn(&self, mut request: LaunchRequest) -> io::Result<ChildProcess> {
        let program = request.program;
        let mut cmd = Command::new(&program);
        let files = &mut request.open_files;
        cmd.args(request.args)
            .env_clear()
            .envs(request.env)
            .current_dir(request.working_dir)
            .stdin(stream(files.remove_fd(0))?)
            .stdout(stream(files.remove_fd(1))?)
            .stderr(stream(files.remove_fd(2))?);
        if files.iter_fds().next().is_some() {
            return Err(io::Error::other(
                "case commands use only stdin, stdout and stderr",
            ));
        }
        self.children.prepare(&mut cmd).map_err(io::Error::other)?;
        #[cfg(unix)]
        let wait = {
            use std::os::unix::process::CommandExt;
            cmd.arg0(request.argv0).process_group(0);
            let child = tokio::process::Command::from(cmd)
                .kill_on_drop(true)
                .spawn()?;
            let running = Running(child);
            let id = running.group().expect("newly spawned process has a PID");
            self.groups
                .lock()
                .expect("case child list poisoned")
                .push(id);
            let observation = kio_ci_scheduler::JobProbe::observe_child(id.as_raw() as u32);
            async move {
                let _observation = observation;
                running.wait().await
            }
        };
        #[cfg(windows)]
        let wait = {
            let task =
                tokio::task::spawn_blocking(move || kio_ci_scheduler::script_status(&mut cmd));
            async move { task.await.map_err(io::Error::other)? }
        };
        let failure = Arc::clone(&self.last_failure);
        Ok(ChildProcess::from_future(async move {
            let status = wait.await?;
            if !status.success() {
                // A script can handle failures. Keep this out of its byte streams
                // and show it only when the script itself fails a check.
                let name = program.file_name().unwrap_or(program.as_os_str());
                *failure.lock().expect("case failure poisoned") = Some(format!(
                    "last unsuccessful external command: {name:?} ({status})"
                ));
            }
            Ok(std::process::Output {
                status,
                stdout: Vec::new(),
                stderr: Vec::new(),
            }
            .into())
        }))
    }
}

#[cfg(unix)]
struct Running(tokio::process::Child);

#[cfg(unix)]
impl Running {
    fn group(&self) -> Option<nix::unistd::Pid> {
        self.0
            .id()
            .map(|pid| nix::unistd::Pid::from_raw(pid as i32))
    }

    async fn wait(mut self) -> io::Result<std::process::ExitStatus> {
        self.0.wait().await
    }
}

#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        use nix::{
            sys::signal::{Signal, killpg},
            unistd::getpgid,
        };
        // Tokio clears the ID on successful wait. Only a still-owned
        // leader authorizes cancellation of its whole process group.
        if let Some(id) = self.group()
            && id.as_raw() > 1
            && getpgid(Some(id)) == Ok(id)
        {
            let _ = killpg(id, Signal::SIGKILL);
        }
    }
}
