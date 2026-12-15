//! Render only the environment changes from a verified selection.
//! Finish validation before writing any part of a shell or workflow file.
use super::{Environment, request::Request, verified};
use std::{borrow::Cow, path::Path};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Shell,
    GitHub,
}

pub(super) fn export(from: &Path, args: &[String]) -> Result<i32, String> {
    let mut format = None;
    let mut selection = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--format=sh" if format.is_none() => format = Some(Format::Shell),
            "--format=github" if format.is_none() => format = Some(Format::GitHub),
            _ => selection.push(arg.clone()),
        }
    }
    let format = format.ok_or("choose --format=sh or --format=github")?;
    let request = Request::parse("env", &selection)?;
    let selected = verified::for_pins(from, &request.groups[0], &request.helpers)?;
    print!("{}", render(&selected, format)?);
    Ok(0)
}

// Git Bash reads a POSIX list. Later Actions steps need the native
// Windows path list even if the step writing the file uses Bash.
fn search_path(path: &str, format: Format) -> Result<Cow<'_, str>, String> {
    if cfg!(windows) && format == Format::Shell {
        let out = std::process::Command::new("cygpath")
            .args(["-up", "--", path])
            .output()
            .map_err(|e| format!("cannot prepare Git Bash PATH: {e}"))?;
        let text = String::from_utf8(out.stdout).map_err(|_| "non-UTF-8 Git Bash PATH")?;
        let converted = text.trim_end_matches(['\r', '\n']);
        if !out.status.success() || converted.is_empty() {
            return Err("cannot convert PATH for Git Bash".into());
        }
        return Ok(Cow::Owned(converted.to_owned()));
    }
    Ok(Cow::Borrowed(path))
}

fn render(selected: &Environment, format: Format) -> Result<String, String> {
    let mut text = String::new();
    let search = search_path(selected.search.to_str().ok_or("non-UTF-8 PATH")?, format)?;
    let changes = selected
        .variables
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_deref()));
    for (name, value) in changes.chain([("PATH", Some(std::ffi::OsStr::new(search.as_ref())))]) {
        if name.is_empty()
            || name.as_bytes()[0].is_ascii_digit()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(format!("invalid exported variable {name:?}"));
        }
        let content = value
            .unwrap_or_default()
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 {name}"))?;
        if content.contains(['\n', '\r']) {
            return Err(format!("newline in exported {name}"));
        }
        let line = match format {
            Format::Shell if value.is_none() => format!("unset {name}"),
            Format::Shell => format!("export {name}='{}'", content.replace('\'', "'\\''")),
            Format::GitHub => format!("{name}={content}"),
        };
        text.push_str(&line);
        text.push('\n');
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_values_are_single_line_and_literal() {
        let mut selected = Environment {
            program: "rustc".into(),
            search: "a b".into(),
            variables: [("X".into(), Some("a 'b'=$HOME".into()))].into(),
        };
        assert_eq!(
            render(&selected, Format::GitHub).unwrap(),
            "X=a 'b'=$HOME\nPATH=a b\n"
        );
        for bad in ["ok\nEXTRA=x", "ok\rEXTRA=x"] {
            selected.variables.insert("X".into(), Some(bad.into()));
            assert!(render(&selected, Format::GitHub).is_err());
        }
        selected.variables.insert("X".into(), None);
        selected.variables.insert("1NAME".into(), None);
        assert!(render(&selected, Format::GitHub).is_err());
    }
}
