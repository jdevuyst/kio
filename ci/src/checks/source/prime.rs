//! The marker describes the original regular modules. A generated
//! package or an interrupted fetch must not change a tracked verdict.
use super::Mode;
use kio_ci_scheduler::Work;
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

pub(super) fn tracked(work: &Work, dir: &Path, mode: Mode) -> Result<(), String> {
    let case = dir.parent().expect("case workdir");
    let mut cmd = Command::new("git");
    cmd.current_dir(case).args(["ls-files", "-z", "--", "."]);
    let output = work.output(cmd)?;
    if !output.status.success() {
        return Err(format!(
            "cannot list tracked case files: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let tracked = output
        .stdout
        .split(|&b| b == 0)
        .filter(|bytes| !bytes.is_empty())
        .map(crate::git::path)
        .collect::<Result<BTreeSet<_>, _>>()?;
    verify(dir, mode, |relative| {
        Ok(tracked.is_empty()
            || tracked.contains(relative)
            || (!relative.as_os_str().as_encoded_bytes().is_ascii()
                && git_matches(work, case, relative)?))
    })
}

pub(in crate::checks) fn generated(dir: &Path) -> Result<(), String> {
    verify(dir, Mode::Check, |_| Ok(true))
}

fn verify(
    dir: &Path,
    mode: Mode,
    include: impl Fn(&Path) -> Result<bool, String>,
) -> Result<(), String> {
    let case = dir.parent().expect("case workdir");
    let mut files = Vec::new();
    discover(dir, dir, &mut Vec::new(), &mut files)
        .map_err(|e| format!("cannot discover sources in {}: {e}", dir.display()))?;
    files.sort();

    let mut found = false;
    let mut rejection = None;
    for path in files {
        let relative = path.strip_prefix(case).expect("source under case");
        if !include(relative)? {
            continue;
        }
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let source = std::str::from_utf8(&bytes);
        let is_module = match source {
            Ok(text) => regular_module(text),
            Err(_) => regular_module(&String::from_utf8_lossy(&bytes)),
        };
        if !is_module {
            continue;
        }
        found = true;
        if rejection.is_none() {
            let result = source
                .map_err(|e| e.to_string())
                .and_then(|text| kio_prime_check::parse_module(text).map_err(|e| e.to_string()));
            if let Err(error) = result {
                rejection = Some(format!("{}: {error}", relative.display()));
            }
        }
    }
    let present = crate::corpus::prime_marker(case)?;
    if mode == Mode::Update {
        let marker = case.join("IS_KIO_PRIME");
        let should_mark = found && rejection.is_none();
        if present && !should_mark {
            fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
            println!("removed {}", marker.display());
        } else if !present && should_mark {
            fs::File::create_new(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
            println!("created {}", marker.display());
        }
        return Ok(());
    }
    match (present, found, rejection) {
        (true, false, _) => Err("IS_KIO_PRIME present without any regular modules".into()),
        (true, _, Some(error)) => Err(format!(
            "IS_KIO_PRIME present but a module is not Kio′: {error}"
        )),
        (false, true, None) => {
            Err("missing IS_KIO_PRIME: every regular module parses as Kio′".into())
        }
        _ => Ok(()),
    }
}

// Filesystem and index paths can use different Unicode normalization.
fn git_matches(work: &Work, case: &Path, relative: &Path) -> Result<bool, String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(case)
        .args(["--literal-pathspecs", "ls-files", "--error-unmatch", "--"])
        .arg(relative);
    let output = work.output(cmd)?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "cannot check tracked source {}: {}",
            relative.display(),
            String::from_utf8_lossy(&output.stderr)
        )),
    }
}

fn discover(
    root: &Path,
    dir: &Path,
    ancestors: &mut Vec<PathBuf>,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let target = dir.canonicalize()?;
    if ancestors.contains(&target) {
        return Err(io::Error::other(format!(
            "directory cycle at {}",
            dir.display()
        )));
    }
    ancestors.push(target);
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        if dir == root && name == "out" {
            continue;
        }
        let path = item.path();
        let metadata = fs::metadata(&path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        if metadata.is_dir() {
            discover(root, &path, ancestors, files)?;
        } else if metadata.is_file()
            && name.as_encoded_bytes().ends_with(b".kio")
            && !name.as_encoded_bytes().ends_with(b".pkg.kio")
        {
            files.push(path);
        }
    }
    ancestors.pop();
    Ok(())
}

fn regular_module(source: &str) -> bool {
    source
        .lines()
        .map(str::trim_start)
        .find(|line| !line.is_empty() && !line.starts_with("//"))
        .and_then(|line| line.strip_prefix("mod"))
        .is_some_and(|rest| {
            rest.is_empty() || rest.starts_with("//") || rest.starts_with(char::is_whitespace)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_and_refreshing_agree_on_prime_marker_shape() {
        let case = std::env::temp_dir().join(format!("kio-ci-prime-marker-{}", std::process::id()));
        fs::create_dir(&case).unwrap();
        let dir = case.join("workdir");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("example.kio"), "mod example;\n").unwrap();
        let marker = case.join("IS_KIO_PRIME");
        let run = |mode| verify(&dir, mode, |_| Ok(true));
        run(Mode::Update).unwrap();
        run(Mode::Check).unwrap();
        fs::write(&marker, "\n").unwrap();
        let rejects_marker = || {
            let refresh = run(Mode::Update).unwrap_err();
            assert!(refresh.contains("empty regular marker"));
            assert_eq!(run(Mode::Check).unwrap_err(), refresh);
            assert_eq!(crate::corpus::prime_marker(&case).unwrap_err(), refresh);
        };
        rejects_marker();
        assert_eq!(fs::read(&marker).unwrap(), b"\n");
        fs::remove_file(&marker).unwrap();
        #[cfg(unix)]
        {
            let target = case.join("other");
            fs::write(&target, "").unwrap();
            std::os::unix::fs::symlink(&target, &marker).unwrap();
            rejects_marker();
            assert_eq!(fs::read_link(&marker).unwrap(), target);
            fs::remove_file(&marker).unwrap();
        }
        fs::create_dir(&marker).unwrap();
        rejects_marker();
        assert!(marker.is_dir());
        fs::remove_dir_all(case).unwrap();
    }
}
