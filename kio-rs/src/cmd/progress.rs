//! For operations that remain silent until they return. Stop and clear the
//! transient stderr line before the caller prints results or diagnostics.

pub(crate) fn during<T>(operation: &str, work: impl FnOnce() -> T) -> T {
    during_with_detail(operation, None::<fn() -> Option<String>>, work)
}

// Browser builds share the command layer but have no terminal or progress thread.
#[cfg(not(any(unix, windows)))]
pub(crate) fn during_with_detail<T>(
    _operation: &str,
    _detail: Option<impl Fn() -> Option<String> + Send>,
    work: impl FnOnce() -> T,
) -> T {
    work()
}

#[cfg(any(unix, windows))]
pub(crate) fn during_with_detail<T>(
    operation: &str,
    detail: Option<impl Fn() -> Option<String> + Send>,
    work: impl FnOnce() -> T,
) -> T {
    use std::io::{self, Write};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    use crate::diagnostic::ColorMode;

    if ColorMode::for_stderr() == ColorMode::Never {
        return work();
    }
    std::thread::scope(|scope| {
        let (done, wait) = mpsc::channel::<()>();
        scope.spawn(move || {
            let mut previous = None;
            while wait.recv_timeout(Duration::from_millis(500)) == Err(RecvTimeoutError::Timeout) {
                let text = detail
                    .as_ref()
                    .and_then(|f| f())
                    .unwrap_or_else(|| format!("{operation}…"));
                let columns = terminal_size::terminal_size_of(io::stderr())
                    .map_or(80, |(w, _)| usize::from(w.0));
                let text = fit(&text, columns);
                if previous.as_ref() != Some(&text) {
                    let _ = write!(io::stderr(), "\r\x1b[2K\x1b[36m{text}\x1b[0m");
                    previous = Some(text);
                }
                if detail.is_none() {
                    let _ = wait.recv();
                    break;
                }
            }
            if previous.is_some() {
                let _ = write!(io::stderr(), "\r\x1b[2K");
            }
        });
        let result = work();
        drop(done);
        result
    })
}

#[cfg(any(unix, windows))]
fn fit(text: &str, columns: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    // Keep the position and elapsed time at the end of a long path.
    // Leave one column unused to avoid wrapping at the right margin.
    let mut width = 0;
    let mut suffix = text.len();
    for (i, c) in text.char_indices().rev() {
        width += c.width().unwrap_or(0);
        if width >= columns {
            return if columns < 2 {
                String::new()
            } else {
                format!("…{}", &text[suffix..])
            };
        }
        if width + 1 < columns {
            suffix = i;
        }
    }
    text.to_owned()
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn long_progress_keeps_the_location_and_clock() {
        let line = "folder/深い/filename.kio:42:10 (3.2s)";
        for columns in 1..90 {
            let fitted = fit(line, columns);
            assert!(fitted.width() < columns);
            if columns >= 20 {
                assert!(fitted.ends_with(":42:10 (3.2s)"));
            }
        }
        assert_eq!(fit(line, 80), line);
    }
}
