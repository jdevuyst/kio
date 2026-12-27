//! Ephemeral work belongs to one invocation on the execution host.
//! Only the private work directory is disposable. Never remove sibling logs.
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{self, Command},
    time::SystemTime,
};

const ROOT: &str = "scratchpad";
const HELP: &str = "Usage: kio-ci scratchpad path

Print the absolute path of the primary checkout's shared scratchpad.
The directory need not exist. This command creates no files.
Each checkout still keeps its own temporary test and report output.";

pub fn command(repo: &Path, args: &[String]) -> Result<i32, String> {
    use std::io::{IsTerminal, Write};
    if matches!(args, [flag] if flag == "--help" || flag == "-h")
        || matches!(args, [path,flag] if path == "path" && (flag == "--help" || flag == "-h"))
    {
        println!("{}", crate::presentation::help(HELP));
        return Ok(0);
    }
    if args != ["path"] {
        return Err(HELP.into());
    }
    let path = crate::git::primary(repo)?.join(ROOT);
    let mut stdout = io::stdout().lock();
    let text = path.to_string_lossy();
    let output = if stdout.is_terminal() && text.chars().any(char::is_control) {
        writeln!(stdout, "{}", text.escape_debug())
    } else {
        stdout
            .write_all(path.as_os_str().as_encoded_bytes())
            .and_then(|()| stdout.write_all(b"\n"))
    };
    match output {
        Ok(()) => Ok(0),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(0),
        Err(e) => Err(format!("cannot write scratchpad path: {e}")),
    }
}

fn machine() -> Result<String, String> {
    let output = Command::new("hostname")
        .output()
        .map_err(|e| format!("hostname: {e}"))?;
    if !output.status.success() {
        return Err(format!("hostname failed with {}", output.status));
    }
    let fqdn = String::from_utf8(output.stdout).map_err(|e| format!("invalid hostname: {e}"))?;
    let short = fqdn.trim().split('.').next().unwrap_or_default();
    if short.is_empty()
        || !short
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(format!("invalid machine directory name {short:?}"));
    }
    Ok(short.to_owned())
}

pub(crate) struct Scratch {
    run: PathBuf,
    pub(crate) retained: bool,
}

pub(crate) fn machine_directory(root: &Path, leaf: &str) -> Result<PathBuf, String> {
    directory(root, &["ci", &machine()?, leaf])
}

pub(crate) fn report_directory(root: &Path, report: &str) -> Result<PathBuf, String> {
    directory(root, &["reports", report])
}

pub(crate) fn new_report(root: &Path, report: &str) -> Result<PathBuf, String> {
    new_directory(&report_directory(root, report)?, "run-")
}

fn directory(root: &Path, components: &[&str]) -> Result<PathBuf, String> {
    let mut dir = root.to_path_buf();
    for component in std::iter::once(ROOT).chain(components.iter().copied()) {
        if component.is_empty() || Path::new(component).file_name() != Some(component.as_ref()) {
            return Err(format!("invalid scratch directory component {component:?}"));
        }
        dir.push(component);
        match fs::create_dir(&dir) {
            Ok(()) => {}
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && dir.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
            Err(e) => return Err(format!("cannot create {}: {e}", dir.display())),
        }
    }
    Ok(dir)
}

pub(crate) fn create_run(root: &Path) -> Result<PathBuf, String> {
    let runs = machine_directory(root, "runs")?;
    new_directory(&runs, "")
}

pub(crate) fn new_directory(runs: &Path, prefix: &str) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    reserve(runs, prefix, stamp)
}

fn reserve(runs: &Path, prefix: &str, stamp: u128) -> Result<PathBuf, String> {
    // Several workers in this process can read the same clock tick.
    // Only a successful exclusive creation gives us a directory to clean.
    let pid = process::id();
    let mut run = runs.join(format!("{prefix}{stamp}-{pid}"));
    let mut collision = 0_u64;
    loop {
        match fs::create_dir(&run) {
            Ok(()) => return Ok(run),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                collision += 1;
                run = runs.join(format!("{prefix}{stamp}-{collision}-{pid}"));
            }
            Err(e) => return Err(format!("cannot create {}: {e}", run.display())),
        }
    }
}

impl Scratch {
    pub fn create(root: &Path) -> Result<Self, String> {
        let scratch = Self {
            run: create_run(root)?,
            retained: false,
        };
        fs::create_dir(scratch.work())
            .map_err(|e| format!("cannot create {}: {e}", scratch.work().display()))?;
        Ok(scratch)
    }

    pub fn directory(&self) -> &Path {
        &self.run
    }

    pub fn work(&self) -> PathBuf {
        self.run.join("work")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.retained {
            return;
        }
        if let Err(e) = fs::remove_dir_all(self.work())
            && e.kind() != io::ErrorKind::NotFound
        {
            eprintln!("cannot clean {}: {e}", self.work().display());
            return;
        }
        if let Err(e) = fs::remove_dir(&self.run)
            && !matches!(
                e.kind(),
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
            )
        {
            eprintln!("cannot retire {}: {e}", self.run.display());
        }
    }
}

#[test]
fn simultaneous_allocations_do_not_share_a_directory_or_displace_old_entries() {
    let root = new_directory(&std::env::temp_dir(), "kio-reserve-").unwrap();
    let first = reserve(&root, "test-", 1).unwrap();
    fs::write(first.join("owned"), b"first").unwrap();
    let second = reserve(&root, "test-", 1);
    let observed = fs::read(first.join("owned"));
    let distinct = second.as_ref().is_ok_and(|p| p != &first && p.is_dir());
    fs::remove_dir_all(&root).unwrap();
    assert!(distinct, "{second:?}");
    assert_eq!(observed.unwrap(), b"first");
}

#[test]
fn reports_have_private_runs_and_cannot_redirect_an_existing_parent() {
    let root = new_directory(&std::env::temp_dir(), "kio-report-test-").unwrap();
    let first = new_report(&root, "coverage").unwrap();
    assert_eq!(
        first.parent().unwrap(),
        root.join("scratchpad/reports/coverage")
    );
    fs::write(first.join("log"), "retained").unwrap();
    let second = new_report(&root, "coverage").unwrap();
    assert_ne!(first, second);
    assert!(fs::read_dir(second).unwrap().next().is_none());
    assert_eq!(fs::read_to_string(first.join("log")).unwrap(), "retained");
    for name in ["..", "/tmp", "../outside", "coverage/reused"] {
        assert!(new_report(&root, name).is_err());
    }
    fs::write(root.join("scratchpad/reports/file"), "untouched").unwrap();
    assert!(new_report(&root, "file").is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&root, root.join("scratchpad/reports/link")).unwrap();
        assert!(new_report(&root, "link").is_err());
    }
    fs::remove_dir_all(root).unwrap();
}
