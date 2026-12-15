//! A direct child that serves a check until the client work finishes.
//! The service must stay in the foreground and own no background jobs.
use std::{
    io,
    process::{Child, Command, ExitStatus},
};

pub struct Service(Child);

impl Service {
    pub fn start(mut command: Command) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id();
            // SAFETY: only direct Linux system calls and errno lookup
            // between fork and exec. Check for loss of the parent in
            // the interval before the kernel installs the notification.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(
                        libc::PR_SET_PDEATHSIG,
                        libc::SIGTERM as libc::c_ulong,
                        0 as libc::c_ulong,
                        0 as libc::c_ulong,
                        0 as libc::c_ulong,
                    ) == -1
                    {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() as u32 != parent {
                        return Err(io::Error::from_raw_os_error(libc::ECANCELED));
                    }
                    Ok(())
                });
            }
        }
        command.spawn().map(Self)
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    #[cfg(unix)]
    fn shutdown(&mut self) -> bool {
        use std::time::{Duration, Instant};
        // SAFETY: this handle exclusively owns the unreaped direct
        // child. Only signal its PID while it cannot be recycled.
        if unsafe { libc::kill(self.0.id() as libc::pid_t, libc::SIGTERM) } != 0 {
            return false;
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(self.try_wait(), Ok(Some(_))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if !matches!(self.try_wait(), Ok(None)) {
            return;
        }
        #[cfg(unix)]
        if self.shutdown() {
            return;
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn foreground_service_exits_when_its_launching_thread_is_lost() {
    use std::{
        os::unix::process::ExitStatusExt,
        time::{Duration, Instant},
    };
    // Retain the handle past thread exit. Normal Drop cleanup would mask
    // a missing kernel notification.
    let mut service = std::thread::spawn(|| {
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        Service::start(cmd).unwrap()
    })
    .join()
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = service.try_wait().unwrap() {
            assert_eq!(status.signal(), Some(libc::SIGTERM));
            return;
        }
        assert!(
            Instant::now() < deadline,
            "service survived loss of its owner"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
