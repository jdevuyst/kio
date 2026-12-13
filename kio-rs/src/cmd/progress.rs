//! For operations that remain silent until they return. Stop and clear the
//! transient stderr line before the caller prints results or diagnostics.

use std::io::{self, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use crate::diagnostic::ColorMode;

pub(crate) fn during<T>(operation: &str, work: impl FnOnce() -> T) -> T {
    if ColorMode::for_stderr() == ColorMode::Never {
        return work();
    }
    std::thread::scope(|scope| {
        let (done, wait) = mpsc::channel::<()>();
        scope.spawn(move || {
            if wait.recv_timeout(Duration::from_millis(500)) == Err(RecvTimeoutError::Timeout) {
                let _ = write!(io::stderr(), "\r\x1b[36m{operation}…\x1b[0m");
                let _ = wait.recv();
                let _ = write!(io::stderr(), "\r\x1b[2K");
            }
        });
        let result = work();
        drop(done);
        result
    })
}
