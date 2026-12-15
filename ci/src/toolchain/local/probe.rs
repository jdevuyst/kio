//! Version queries use the executable and environment the worker will use.
//! Some compilers print the version on stderr. Keep both streams together.
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub(in crate::toolchain) fn query(cmd: Command) -> Option<String> {
    run(cmd, Streams::Combined)
}

// Callers expecting an exact value from stdout choose how to handle
// diagnostics separately, including warnings on a successful query.
pub(in crate::toolchain) fn stdout(cmd: Command) -> Option<String> {
    run(cmd, Streams::Stdout)
}

enum Streams {
    Combined,
    Stdout,
}

fn run(mut cmd: Command, streams: Streams) -> Option<String> {
    let (read, write) = io::pipe().ok()?;
    if matches!(streams, Streams::Combined) {
        cmd.stderr(write.try_clone().ok()?);
    }
    let mut child = cmd.stdin(Stdio::null()).stdout(write).spawn().ok()?;
    drop(cmd);
    let (send, receive) = mpsc::channel();
    let deadline = Instant::now() + Duration::from_secs(8);
    thread::spawn(move || {
        // Bound the reply even for a misconfigured wrapper.
        let mut bytes = Vec::new();
        let result = read.take(65537).read_to_end(&mut bytes).map(|_| bytes);
        let _ = send.send(result);
    });
    let result = receive.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    if let Ok(Ok(bytes)) = result
        && bytes.len() <= 65536
    {
        // A program may close its output before it exits.
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return (status.success() && !bytes.is_empty())
                        .then(|| String::from_utf8_lossy(&bytes).into_owned());
                }
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(1)),
                _ => break,
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}
