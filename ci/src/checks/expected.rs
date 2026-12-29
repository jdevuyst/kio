//! Compare captured bytes at the case boundary. Only regular expressions
//! need an external matcher. Git provides POSIX EREs on all runner hosts.
use crate::corpus::{Entry, Stderr};
use kio_ci_scheduler::Work;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output},
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) const STALE: &str = "KNOWN_FAILING now passes, remove the marker";

enum Action {
    Check,
    Show(Box<str>),
    Refresh(super::refresh::Capture),
}

enum LibraryReport {
    OptionalLaws,
    RequireLaws,
}

pub(super) struct Expected {
    known_failing: bool,
    library_report: Option<LibraryReport>,
    status: u8,
    stdout: Vec<u8>,
    stderr: Stderr,
    action: Action,
}

impl Expected {
    pub fn load(entry: &Entry<'_>, stderr: Stderr) -> Result<Self, String> {
        let case = entry.dir;
        let status = entry.case.status;
        // Routing uses a number. The output oracle compares bytes, including
        // whitespace and leading zeros, allowing only one final newline.
        let exit =
            fs::read(case.join("expected.exit")).map_err(|e| format!("expected.exit: {e}"))?;
        compare("expected.exit", &exit, status.to_string().as_bytes())?;
        let stdout =
            fs::read(case.join("expected.stdout")).map_err(|e| format!("expected.stdout: {e}"))?;
        Ok(Self {
            known_failing: entry.case.known_failing,
            library_report: None,
            status,
            stdout,
            stderr,
            action: Action::Check,
        })
    }

    pub fn prime_library(entry: &Entry<'_>, stderr: Stderr) -> Result<Stderr, String> {
        let expected = Self::load(entry, stderr)?;
        if !expected.stdout.is_empty() || expected.stderr != Stderr::Ignore {
            return Err("a Kio′ COMPARE_KIO_PRIME case has no test report. Use an empty expected.stdout and expected.stderr.ignore".into());
        }
        Ok(expected.stderr)
    }

    pub fn library(entry: &Entry<'_>, stderr: Stderr, require_laws: bool) -> Result<Self, String> {
        let mut expected = Self::load(entry, stderr)?;
        expected.library_report = Some(if require_laws {
            LibraryReport::RequireLaws
        } else {
            LibraryReport::OptionalLaws
        });
        Ok(expected)
    }

    pub fn show_as(&mut self, id: &str) {
        self.action = Action::Show(id.into());
    }

    pub fn capture(&mut self, capture: super::refresh::Capture) {
        self.action = Action::Refresh(capture);
    }

    pub fn check(&self, work: &Work, scratch: &Path, actual: &Output) -> Result<(), String> {
        self.compare_output(
            work,
            scratch,
            actual.status.code(),
            &actual.stdout,
            &actual.stderr,
            None,
        )
    }

    pub fn check_script(
        &self,
        work: &Work,
        scratch: &Path,
        result: &crate::shell::Captured,
        version: Option<&str>,
    ) -> Result<(), String> {
        self.compare_output(
            work,
            scratch,
            Some(i32::from(result.status)),
            &result.stdout,
            &result.stderr,
            version,
        )
        .map_err(|error| result.explain(error))
    }

    pub fn compare_output(
        &self,
        work: &Work,
        scratch: &Path,
        status: Option<i32>,
        stdout: &[u8],
        stderr: &[u8],
        version: Option<&str>,
    ) -> Result<(), String> {
        if let Action::Show(id) = &self.action {
            display(id, version, status, stdout, stderr)
                .map_err(|e| format!("printing output for {id}: {e}"))?;
        }
        let mut failures = Vec::new();
        if status != Some(i32::from(self.status)) {
            let got = status.map_or_else(|| "signal".to_owned(), |code| code.to_string());
            failures.push(format!("expected exit {}, got {got}", self.status));
        }
        let refresh = matches!(self.action, Action::Refresh(_));
        if !refresh && let Err(reason) = compare("stdout", &self.stdout, stdout) {
            failures.push(reason);
        }
        if matches!(self.library_report, Some(LibraryReport::RequireLaws))
            && status == Some(0)
            && !stdout
                .split(|&byte| byte == b'\n')
                .any(|line| line.trim_ascii_start().starts_with(b"pass equiv "))
        {
            failures.push("kio test did not report a passing equiv law".into());
        }
        let mut valid = true;
        match &self.stderr {
            Stderr::Ignore => (),
            Stderr::Exact(expected) => {
                if !refresh && let Err(reason) = compare("stderr", expected, stderr) {
                    failures.push(reason);
                }
            }
            Stderr::Patterns(patterns) => {
                if let Err(error) = check_patterns(work, scratch, patterns, stderr, &mut failures) {
                    valid = false;
                    failures.push(error);
                }
            }
        }
        // A missing command, interrupted process or broken matcher cannot
        // confirm that a contributor's test still exposes its bug.
        // A stale report after a successful library test cannot reproduce
        // a compiler failure.
        if self.known_failing
            && valid
            && matches!(status, Some(0..=125))
            && !(self.library_report.is_some() && status == Some(0))
        {
            if failures.is_empty() {
                return Err(STALE.into());
            }
            return Ok(());
        }
        if failures.is_empty() {
            if let Action::Refresh(capture) = &self.action {
                let Some(code @ 0..=125) = status else {
                    return Err("cannot record a signal or failed invocation".into());
                };
                capture
                    .set(super::refresh::Actual {
                        stdout: stdout.to_owned(),
                        stderr: matches!(self.stderr, Stderr::Exact(_)).then(|| stderr.to_owned()),
                        status: code,
                    })
                    .map_err(|_| "multiple outputs for one expected file")?;
            }
            return Ok(());
        }
        if !matches!(self.stderr, Stderr::Exact(_)) && !stderr.is_empty() {
            failures.push(format!(
                "actual stderr:\n{}",
                String::from_utf8_lossy(stderr)
            ));
        }
        Err(failures.join("\n"))
    }
}

fn display(
    id: &str,
    version: Option<&str>,
    status: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
) -> std::io::Result<()> {
    let mut out = std::io::stderr().lock();
    write!(out, "case {id}")?;
    if let Some(v) = version {
        write!(out, " ({v})")?;
    }
    let exit = status.map_or_else(|| "signal".into(), |code| code.to_string());
    writeln!(out, " exit {exit}")?;
    for (name, bytes) in [("stdout", stdout), ("stderr", stderr)] {
        writeln!(out, "{name} ({} bytes)", bytes.len())?;
        out.write_all(bytes)?;
        if !bytes.is_empty() && !bytes.ends_with(b"\n") {
            writeln!(out)?;
        }
    }
    Ok(())
}

fn literal_ere(pattern: &str) -> bool {
    !pattern.is_empty()
        && pattern.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        && !pattern.contains([
            '.', '^', '$', '*', '+', '?', '(', ')', '[', ']', '{', '}', '|', '\\',
        ])
}

fn check_patterns(
    work: &Work,
    scratch: &Path,
    patterns: &[String],
    stderr: &[u8],
    failures: &mut Vec<String>,
) -> Result<(), String> {
    // Read the same file for every pattern. A single list of -e arguments
    // would accept any one of the expressions instead of requiring each.
    let mut file = None;
    let mut errors = Vec::new();
    let mut unmatched = Vec::new();
    for pattern in patterns {
        let found = if literal_ere(pattern) {
            stderr
                .windows(pattern.len())
                .any(|s| s == pattern.as_bytes())
        } else {
            let name = match &file {
                Some(name) => name,
                None => {
                    static NEXT: AtomicUsize = AtomicUsize::new(0);
                    let name = format!("stderr-{}", NEXT.fetch_add(1, Ordering::Relaxed));
                    fs::File::create_new(scratch.join(&name))
                        .and_then(|mut writer| writer.write_all(stderr))
                        .map_err(|e| format!("cannot save stderr for matching: {e}"))?;
                    file.insert(name)
                }
            };
            let mut grep = Command::new("git");
            grep.current_dir(scratch).args([
                "grep",
                "--no-index",
                "--no-exclude-standard",
                "--no-textconv",
                "--threads=1",
                "-a",
                "-q",
                "-E",
                "-e",
                pattern,
                "--",
                name,
            ]);
            let output = work.output(grep).map_err(|e| format!("git grep: {e}"))?;
            match output.status.code() {
                Some(0) => true,
                Some(1) => false,
                _ => {
                    errors.push(format!(
                        "git grep failed for {pattern:?} ({}): {}",
                        output.status,
                        String::from_utf8_lossy(&output.stderr).trim_end()
                    ));
                    continue;
                }
            }
        };
        if !found {
            unmatched.push(format!("unmatched regex: {pattern}"));
        }
    }
    if let Some(name) = file {
        fs::remove_file(scratch.join(name)).map_err(|e| format!("cannot remove stderr: {e}"))?;
    }
    if !unmatched.is_empty() {
        failures.push(format!("stderr.grep mismatch:\n{}", unmatched.join("\n")));
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(())
}

fn compare(label: &str, expected: &[u8], actual: &[u8]) -> Result<(), String> {
    fn normalize(bytes: &[u8]) -> &[u8] {
        bytes.strip_suffix(b"\n").unwrap_or(bytes)
    }
    if normalize(expected) == normalize(actual) {
        return Ok(());
    }
    Err(format!(
        "{label} mismatch\nexpected {:?}\nactual {:?}",
        String::from_utf8_lossy(expected),
        String::from_utf8_lossy(actual)
    ))
}

#[cfg(test)]
mod tests {
    use super::{compare, literal_ere};

    #[test]
    fn operators_always_go_through_the_matcher() {
        assert!(literal_ere("warming up"));
        for p in [
            "", "^word", "x$", "abc.*", "a|b", r"x\.y", "a+", "(foo)", "[ab]", "a{3}", "a?", "a\nb",
        ] {
            assert!(!literal_ere(p), "{p:?}");
        }
    }
    #[test]
    fn only_one_final_newline_is_optional() {
        for (a, b) in [(b"".as_slice(), b"\n".as_slice()), (b"line\n", b"line")] {
            assert!(compare("stdout", a, b).is_ok());
            assert!(compare("stderr", b, a).is_ok());
        }
        for b in [b"line\n\n".as_slice(), b"line\r\n", b"lin\ne", b"line\0"] {
            assert!(compare("stdout", b"line", b).is_err());
        }
    }
}
