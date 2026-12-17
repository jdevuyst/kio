//! Keep the ordinary compiler build warm between edits. A build enters the
//! same queue as an explicit `exec cargo build`. Waiting for edits holds no slot.
use crate::digest::Key;
use std::{
    cell::Cell,
    env, io,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

const HELP: &str = "Usage: kio-ci watch-builds [--debounce=SECONDS] [--poll=SECONDS] [--once]
Rebuild the ordinary kio-rs debug binaries after edits. Ctrl-C stops the watcher.
  --debounce=SECONDS  Wait for edits to settle (default 2, may be zero)
  --poll=SECONDS      Scan Rust sources and Cargo inputs (default 1, positive)
  --once              Build immediately and return the Cargo exit status";

struct Options {
    debounce: Duration,
    poll: Duration,
    once: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut debounce = None;
    let mut poll = None;
    let mut once = false;
    for arg in args {
        if arg == "--once" && !once {
            once = true;
            continue;
        }
        let (key, value) = arg.split_once('=').ok_or(HELP)?;
        let n = value
            .parse::<u64>()
            .map_err(|_| format!("invalid duration {arg:?}\n{HELP}"))?;
        let value = Duration::from_secs(n);
        match key {
            "--debounce" if debounce.is_none() => debounce = Some(value),
            "--poll" if poll.is_none() && n > 0 => poll = Some(value),
            _ => return Err(format!("invalid option {arg:?}\n{HELP}")),
        }
    }
    Ok(Options {
        debounce: debounce.unwrap_or(Duration::from_secs(2)),
        poll: poll.unwrap_or(Duration::from_secs(1)),
        once,
    })
}

fn present(dir: &Path) -> Result<bool, String> {
    for (name, directory) in [("Cargo.toml", false), ("src", true)] {
        match dir.join(name).metadata() {
            Ok(m) if (directory && m.is_dir()) || (!directory && m.is_file()) => (),
            Ok(_) => {
                return Err(format!(
                    "unexpected kind of entry at {}",
                    dir.join(name).display()
                ));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(format!("{}: {e}", dir.join(name).display())),
        }
    }
    Ok(true)
}

fn inputs(dir: &Path) -> Result<Option<String>, String> {
    if !present(dir)? {
        return Ok(None);
    }
    let mut key = Key::default();
    let scan = key
        .directory(dir, "src", true, |name| name.ends_with(".rs"))
        .and_then(|()| {
            key.directory(dir, ".", false, |name| {
                matches!(name, "Cargo.toml" | "Cargo.lock" | "build.rs")
            })
        });
    match scan {
        Ok(()) => Ok(Some(key.finish())),
        Err(_) if !present(dir)? => Ok(None),
        Err(e) => Err(e),
    }
}

fn build(dir: &Path, cancel: &dyn Fn() -> io::Result<bool>) -> Result<i32, String> {
    let mut cmd = Command::new(env::current_exe().map_err(|e| e.to_string())?);
    cmd.current_dir(dir).args(["exec", "cargo", "build"]);
    let start = Instant::now();
    eprintln!("watch-builds: starting kio-rs build");
    let status = kio_ci_scheduler::run_until(cmd, cancel)
        .map_err(|e| format!("building {}: {e}", dir.display()))?;
    eprintln!(
        "watch-builds: kio-rs exited {status} after {:.1}s",
        start.elapsed().as_secs_f64()
    );
    Ok(status)
}

pub fn run(root: &Path, args: &[String]) -> Result<i32, String> {
    if args == ["-h"] || args == ["--help"] {
        println!("{}", crate::presentation::help(HELP));
        return Ok(0);
    }
    let options = parse(args)?;
    let dir = crate::git::worktree(root)?.join("kio-rs");
    if options.once {
        return if present(&dir)? {
            build(&dir, &|| Ok(false))
        } else {
            Ok(0)
        };
    }
    let mut previous = None;
    let mut pending = None;
    while let Some(key) = inputs(&dir)? {
        if previous.as_ref() != Some(&key) {
            previous = Some(key);
            pending = Some(Instant::now());
        }
        if pending.is_some_and(|time| time.elapsed() >= options.debounce) {
            pending = None;
            let poll = Cell::new(Instant::now());
            let changed = Cell::new(false);
            let code = build(&dir, &|| {
                if poll.get().elapsed() < options.poll {
                    return Ok(false);
                }
                let now = inputs(&dir).map_err(io::Error::other)?;
                poll.set(Instant::now());
                changed.set(now != previous);
                Ok(changed.get())
            })?;
            if matches!(code, 129 | 130 | 143) {
                return Ok(code);
            }
            if changed.get() {
                // The old process tree has drained. Rebuild even if the user
                // has since reverted the edit that cancelled the previous pass.
                eprintln!("watch-builds: cancelled stale build");
                previous = None;
            } else if code != 0 {
                eprintln!("watch-builds: build failed, waiting for the next edit");
            }
            continue;
        }
        thread::sleep(options.poll);
    }
    eprintln!("watch-builds: kio-rs crate no longer present, exiting");
    Ok(0)
}
