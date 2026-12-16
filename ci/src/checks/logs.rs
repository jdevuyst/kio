//! One writer observes the same events as the live monitor. Publish
//! the exit status only after the last job and the final report.
use super::results::{Event, command};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process,
    time::Instant,
};

pub(super) enum Destination<'a> {
    Automatic,
    Explicit(&'a Path),
}

pub(super) struct Logs {
    dir: PathBuf,
    run: File,
    start: Instant,
    completed: usize,
    error: Option<io::Error>,
}

impl Logs {
    fn open(root: &Path, dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let metadata = dir.symlink_metadata()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const REPARSE_POINT: u32 = 0x400;
            if metadata.file_attributes() & REPARSE_POINT != 0 {
                return Err(io::Error::other("log directory is a reparse point"));
            }
        }
        if !metadata.is_dir() || fs::read_dir(&dir)?.next().transpose()?.is_some() {
            return Err(io::Error::other("expected a new or empty directory"));
        }
        let mut run = File::create_new(dir.join("run.log"))?;
        fs::create_dir(dir.join("checks"))?;
        writeln!(run, "PID {}", process::id())?;
        if let Ok(head) = process::Command::new("git")
            .current_dir(root)
            .args(["rev-parse", "--verify", "HEAD"])
            .output()
            && head.status.success()
        {
            writeln!(run, "HEAD {}", String::from_utf8_lossy(&head.stdout).trim())?;
        }
        Ok(Self {
            dir,
            run,
            start: Instant::now(),
            completed: 0,
            error: None,
        })
    }

    pub fn replay(&mut self, args: &[String]) -> Result<(), String> {
        writeln!(
            self.run,
            "Repeat: {}",
            command(args.iter().map(String::as_str))
        )
        .map_err(|e| self.message(e))
    }

    fn write_event(&mut self, event: &Event<'_>) -> io::Result<()> {
        let elapsed = self.start.elapsed().as_secs_f64();
        match event {
            Event::Started(id, _, _) => writeln!(self.run, "{elapsed:.3}s START {id}"),
            Event::Deferred(id, reason) => writeln!(self.run, "{elapsed:.3}s DEFER {id}: {reason}"),
            Event::Retrying(id, _) => writeln!(self.run, "{elapsed:.3}s RETRY {id} in isolation"),
            Event::Finished(id, verdict, _) => {
                self.completed += 1;
                let name = format!("checks/{:06}.log", self.completed);
                let result = match verdict {
                    Ok(detail) => format!("PASS {id}: {detail}"),
                    Err(error) => format!("FAIL {id}\n{error}"),
                };
                writeln!(self.run, "{elapsed:.3}s {name} {result}")?;
                writeln!(File::create_new(self.dir.join(name))?, "{result}")
            }
        }
    }

    // Drain the workers and deliver their diagnostics even if storage fills.
    pub fn observe(&mut self, event: &Event<'_>) {
        if self.error.is_none() {
            self.error = self.write_event(event).err();
        }
    }

    pub fn timing(&mut self, row: &impl serde::Serialize) {
        if self.error.is_none() {
            let json = serde_json::to_string(row).expect("serializable job measurements");
            self.error = writeln!(self.run, "TIMING {json}").err();
        }
    }

    fn message(&self, e: io::Error) -> String {
        format!("cannot retain logs in {}: {e}", self.dir.display())
    }

    fn finish(&mut self, result: &Result<i32, String>) -> io::Result<()> {
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        let code = match result {
            Ok(status) => *status,
            Err(error) => {
                writeln!(self.run, "ERROR {error}")?;
                2
            }
        };
        writeln!(self.run, "Finished {} checks, exit {code}", self.completed)?;
        self.run.flush()?;
        let temp = self.dir.join(".exit.tmp");
        writeln!(File::create_new(&temp)?, "{code}")?;
        let status = self.dir.join("exit");
        match status.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(temp, status),
            Err(e) => Err(e),
            Ok(_) => Err(io::Error::other("unexpected exit file")),
        }
    }
}

pub(super) fn record(
    root: &Path,
    destination: Option<Destination<'_>>,
    run: impl FnOnce(Option<&mut Logs>) -> Result<i32, String>,
) -> Result<i32, String> {
    let dir = match destination {
        None => return run(None),
        Some(Destination::Automatic) => crate::scratch::create_run(root)?,
        Some(Destination::Explicit(path)) => path.to_path_buf(),
    };
    let mut logs = Logs::open(root, dir.clone())
        .map_err(|e| format!("cannot open logs in {}: {e}", dir.display()))?;
    eprintln!("Logs: {}", dir.display());
    let result = run(Some(&mut logs));
    logs.finish(&result).map_err(|e| logs.message(e))?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_or_incomplete_logs_cannot_publish_success() {
        let root = std::env::temp_dir();
        let path = root.join(format!("kio-ci-retain-{}", process::id()));
        fs::create_dir(&path).unwrap();
        let exit = path.join("exit");
        {
            let mut log = Logs::open(&root, path.clone()).unwrap();
            log.observe(&Event::Started("check", Instant::now(), None));
            assert!(
                fs::read_to_string(path.join("run.log"))
                    .unwrap()
                    .contains("START check")
            );
            assert!(!exit.exists());
        }
        assert!(!exit.exists());
        let other = path.join("other");
        let result = record(&root, Some(Destination::Explicit(&other)), |logs| {
            fs::remove_dir(other.join("checks")).unwrap();
            logs.unwrap()
                .observe(&Event::Finished("check", Ok("ok".into()), None));
            Ok(0)
        });
        assert!(result.unwrap_err().contains("cannot retain logs"));
        assert!(!other.join("exit").exists());
        fs::remove_dir_all(path).unwrap();
    }
}
