//! Presentation for human reports. Data streams (paths, shell exports, log
//! files and child output) do not go through these helpers.
use std::{
    env,
    io::{self, IsTerminal, Write},
    time::Duration,
};
use unicode_width::UnicodeWidthChar;

/// False means the consumer stopped reading. Skip further discovery in that case.
pub(crate) fn write_lines(
    mut out: impl std::io::Write,
    rows: impl IntoIterator<Item = impl std::fmt::Display>,
) -> Result<bool, String> {
    for row in rows {
        match writeln!(out, "{row}") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => return Ok(false),
            Err(e) => return Err(format!("writing list: {e}")),
        }
    }
    Ok(true)
}

fn capable(stream: impl IsTerminal) -> bool {
    stream.is_terminal()
        && env::var_os("NO_COLOR").is_none()
        && env::var_os("TERM").as_deref() != Some("dumb".as_ref())
        && env::var_os("CI").is_none()
}

pub(crate) fn can_prompt() -> bool {
    env::var_os("CI").is_none()
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && io::stderr().is_terminal()
}

pub(crate) fn interactive() -> bool {
    capable(io::stderr()) && io::stdout().is_terminal()
}

/// Keep diagnostics multiline without letting embedded terminal controls
/// erase an earlier failure or alter a later line.
pub(crate) fn plain(message: &str) -> std::borrow::Cow<'_, str> {
    let unsafe_char = |c: char| c.is_control() && !matches!(c, '\n' | '\t');
    if !message.contains(unsafe_char) {
        return message.into();
    }
    let mut text = String::with_capacity(message.len());
    for c in message.chars() {
        if unsafe_char(c) {
            text.extend(c.escape_default());
        } else {
            text.push(c);
        }
    }
    text.into()
}

pub(crate) fn span(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        _ => format!(
            "{}h{:02}m{:02}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ),
    }
}

pub fn error(message: &str) {
    let message = plain(message);
    if capable(io::stderr()) {
        eprintln!("\x1b[1;31merror:\x1b[0m {message}");
    } else {
        eprintln!("error: {message}");
    }
}

/// Style help labels alone. The syntax and examples are always copyable.
pub fn help(text: &str) -> String {
    if !capable(io::stdout()) {
        return text.to_owned();
    }
    text.lines()
        .map(|line| {
            if let Some(usage) = line.strip_prefix("Usage: ") {
                format!("{} {usage}", heading("Usage:"))
            } else if line.ends_with(':') && !line.starts_with(char::is_whitespace) {
                heading(line)
            } else if let Some(flag) = line.strip_prefix("  --")
                && let Some((spec, description)) = flag.split_once("  ")
            {
                format!("  {}  {description}", heading(&format!("--{spec}")))
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn size(bytes: u128) -> String {
    let mut value = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB"] {
        if value < 1024.0 || unit == "TiB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{value:.1} {unit}")
            };
        }
        value /= 1024.0;
    }
    unreachable!("the final unit handles any size")
}

pub fn heading(label: &str) -> String {
    if capable(io::stdout()) {
        format!("\x1b[1;36m{label}\x1b[0m")
    } else {
        label.to_owned()
    }
}

/// Keep the cursor on a single line, even for wide text and a narrow tty.
/// A check name may come from a checkout supplied by another contributor.
fn fit(line: &str, columns: usize) -> String {
    let mut width = 0;
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take_while(|c| {
            width += c.width().unwrap_or(0);
            width < columns
        })
        .collect()
}

#[derive(Default)]
pub(crate) struct Progress {
    visible: bool,
}

impl Progress {
    pub(crate) fn show(&mut self, line: &str) {
        let columns =
            terminal_size::terminal_size_of(io::stderr()).map_or(80, |(w, _)| usize::from(w.0));
        let _ = write!(
            io::stderr(),
            "\r\x1b[2K\x1b[36m{}\x1b[0m",
            fit(line, columns)
        );
        self.visible = true;
    }

    pub(crate) fn clear(&mut self) {
        if std::mem::take(&mut self.visible) {
            let _ = write!(io::stderr(), "\r\x1b[2K");
        }
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.clear();
    }
}

/// For a slow, otherwise silent operation. Stop before printing its result.
pub(crate) fn during<T>(message: &str, work: impl FnOnce() -> T) -> T {
    if !interactive() {
        return work();
    }
    std::thread::scope(|scope| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        // A failure to start a cosmetic reporter must not abort the command.
        let _reporter = std::thread::Builder::new().spawn_scoped(scope, move || {
            if wait.recv_timeout(Duration::from_millis(500))
                == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                let mut line = Progress::default();
                line.show(message);
                let _ = wait.recv();
            }
        });
        let result = work();
        drop(done);
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_stop_on_closed_pipes_and_report_other_write_failures() {
        use std::io::{self, ErrorKind};

        struct Fail(ErrorKind);
        impl io::Write for Fail {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        let rows = std::iter::once("first").chain(std::iter::from_fn(|| panic!("read too far")));
        assert!(!write_lines(Fail(ErrorKind::BrokenPipe), rows).unwrap());
        assert!(write_lines(Fail(ErrorKind::PermissionDenied), ["first"]).is_err());
        let mut buf = Vec::new();
        assert!(write_lines(&mut buf, ["first", "second"]).unwrap());
        assert_eq!(buf, b"first\nsecond\n");
    }

    #[test]
    fn reports_keep_diagnostics_visible_and_large_durations_readable() {
        assert_eq!(plain("x\n\ty\r\x1b[2K"), "x\n\ty\\r\\u{1b}[2K");
        assert_eq!(span(59), "59s");
        assert_eq!(span(60), "1m00s");
        assert_eq!(span(3601), "1h00m01s");
    }

    #[test]
    fn transient_text_cannot_move_the_cursor_or_wrap() {
        assert_eq!(fit("a\nb\rc\x1b", 9), "a b c ");
        assert_eq!(fit("a界z", 4), "a界");
        assert_eq!(fit("a界z", 3), "a");
        assert!(fit("a", 1).is_empty());
    }
}
