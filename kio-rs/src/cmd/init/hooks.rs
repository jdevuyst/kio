//! The installed hook runs against Git's index. Its declaration doubles
//! as the ownership record. A locally edited hook remains the user's.
use super::project::{Git, git};
use super::{Error, Result, ask, hint, row};
use std::path::{Path, PathBuf};
use std::{fs, io};

#[cfg(feature = "surface")]
mod staged;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Fmt,
    DocFmt,
    Check,
    Test,
    Sig,
    Build,
    DocCheck,
    Html,
    Md,
    Artifacts,
}
use Kind::*;
const CHECKS: &[(Kind, &str)] = &[
    (Fmt, "fmt"),
    (DocFmt, "doc-fmt"),
    (Check, "check"),
    (Test, "test"),
    (Sig, "sig"),
    (Build, "build"),
    (DocCheck, "doc-check"),
    (Html, "doc-build-html"),
    (Md, "doc-build-md"),
    (Artifacts, "git-artifacts"),
];

#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(super) struct Checks(Vec<Kind>);

impl Checks {
    fn parse(text: &str) -> Result<Self> {
        let mut set = Self::default();
        for name in text.split(',') {
            let Some(&(check, _)) = CHECKS.iter().find(|(_, s)| *s == name.trim()) else {
                return Err(Error::usage(format!(
                    "unknown pre-commit check {name:?}. Run `kio setup --help` for the choices."
                )));
            };
            if !set.has(check) {
                set.0.push(check);
            }
        }
        Ok(set)
    }
    fn has(&self, check: Kind) -> bool {
        self.0.contains(&check)
    }
    fn names(&self) -> String {
        CHECKS
            .iter()
            .filter(|(c, _)| self.has(*c))
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[derive(Debug, Clone)]
pub(super) enum Change {
    Bare,
    Named(Checks),
    Replace(Checks),
}
impl Change {
    pub(super) fn parse(flag: &str) -> Result<Self> {
        match flag.strip_prefix("--git-hooks=") {
            Some(text) => Ok(Self::Named(Checks::parse(text)?)),
            None => Ok(Self::Bare),
        }
    }
    fn resolve(&self, old: &Checks, remove: bool) -> Checks {
        match self {
            Self::Bare if remove => Checks::default(),
            Self::Bare => Self::Named(Checks(vec![Fmt])).resolve(old, false),
            Self::Named(chosen) => Checks(
                CHECKS
                    .iter()
                    .map(|(c, _)| *c)
                    .filter(|c| if chosen.has(*c) { !remove } else { old.has(*c) })
                    .collect(),
            ),
            Self::Replace(set) => set.clone(),
        }
    }
}

#[derive(PartialEq, Eq, Debug, Clone)]
pub(super) enum Hook {
    Available { prefix: String, checks: Checks },
    Custom(String),
    Unavailable,
}

fn script(prefix: &str, checks: &Checks) -> String {
    let quoted = prefix.replace('\'', "'\\''");
    format!(
        "#!/bin/sh\n# Kio pre-commit. Manage with kio setup.\nexec kio setup --run-git-hooks={} '{quoted}'\n",
        checks.names()
    )
}

fn hook_path(root: &Path) -> Result<PathBuf> {
    let output = git(root).args(["rev-parse", "--git-common-dir"]).output()?;
    if !output.status.success() {
        return Err(Error::io("cannot locate the Git hooks directory"));
    }
    let dir = String::from_utf8(output.stdout)
        .map_err(|_| Error::io("cannot read the Git directory path"))?;
    let common = root
        .join(dir.trim_end_matches(['\r', '\n']))
        .canonicalize()?;
    let hooks = common.join("hooks");
    match hooks.symlink_metadata() {
        Ok(m) if m.is_dir() => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => {
            return Err(Error::usage(
                "the Git hooks directory is not a regular directory",
            ));
        }
    }
    Ok(hooks.join("pre-commit"))
}

impl Hook {
    pub(super) fn inspect(root: &Path, state: Git) -> Result<Self> {
        if matches!(state, Git::Unavailable | Git::Blocked) {
            return Ok(Self::Unavailable);
        }
        let custom = |reason: &str| Ok(Self::Custom(reason.to_owned()));
        let configured = git(root)
            .args(["config", "--get", "core.hooksPath"])
            .output()?;
        if configured.status.success() {
            return custom("Git uses a custom core.hooksPath");
        }
        if configured.status.code() != Some(1) {
            return Err(Error::io("cannot inspect Git hooks configuration"));
        }
        if state == Git::Available {
            return Ok(Self::Available {
                prefix: String::new(),
                checks: Checks::default(),
            });
        }
        let relative = git(root).args(["rev-parse", "--show-prefix"]).output()?;
        if !relative.status.success() {
            return Err(Error::io(
                "cannot locate the project within the Git working tree",
            ));
        }
        let prefix = String::from_utf8(relative.stdout)
            .map_err(|_| Error::usage("the Git project path must be UTF-8"))?;
        let prefix = prefix
            .strip_suffix('\n')
            .unwrap_or(&prefix)
            .trim_end_matches('/')
            .to_owned();
        if prefix.chars().any(char::is_control) {
            return custom("project path contains control characters");
        }
        let path = hook_path(root)?;
        let metadata = match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::Available {
                    prefix,
                    checks: Checks::default(),
                });
            }
            result => result?,
        };
        let preserve = || custom("Existing or modified Git pre-commit hook");
        if !metadata.is_file() || metadata.len() > 65536 {
            return preserve();
        }
        #[cfg(unix)]
        if std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 == 0 {
            return preserve();
        }
        let Ok(text) = fs::read_to_string(path) else {
            return preserve();
        };
        let Some(list) = text
            .split_once("--run-git-hooks=")
            .and_then(|(_, rest)| rest.split_once(' '))
            .map(|(names, _)| names)
        else {
            return preserve();
        };
        let Ok(checks) = Checks::parse(list) else {
            return preserve();
        };
        if script(&prefix, &checks) != text {
            return preserve();
        }
        Ok(Self::Available { prefix, checks })
    }

    pub(super) fn status(&self) {
        match self {
            Self::Unavailable => row("Skip", "Pre-commit checks need a Git working tree"),
            Self::Custom(reason) => row("Review", reason),
            Self::Available { checks, .. } if checks.0.is_empty() => {
                row("Optional", "Git pre-commit hook");
                hint("Check staged formatting with `kio setup --git-hooks`.");
            }
            Self::Available { checks, .. } => {
                row("Keep", &format!("Pre-commit checks  {}", checks.names()));
                hint("Remove checks with `kio setup --remove --git-hooks`.");
            }
        }
    }

    pub(super) fn guide(&self) -> Result<Option<Change>> {
        let Self::Available { checks, .. } = self else {
            self.status();
            return Ok(None);
        };
        eprintln!(
            "Pre-commit checks: {}. Use commas or none.",
            CHECKS
                .iter()
                .map(|(_, n)| *n)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let default = if checks.0.is_empty() {
            "none".to_owned()
        } else {
            checks.names()
        };
        loop {
            let list = ask("Checks to keep or install", &default)?;
            if list == "none" {
                return Ok(Some(Change::Replace(Checks::default())));
            }
            match Checks::parse(&list) {
                Ok(set) => return Ok(Some(Change::Replace(set))),
                Err(e) => eprintln!("{}", e.message),
            }
        }
    }

    pub(super) fn plan(
        self,
        change: &Change,
        remove: bool,
        has_git: bool,
        notes: &mut Vec<(&'static str, String)>,
    ) -> Result<Option<Edit>> {
        let Self::Available { ref checks, .. } = self else {
            return Err(Error::usage(match self {
                Self::Custom(reason) => format!("{reason}. Leaving it untouched."),
                _ => "pre-commit checks need a Git working tree".to_owned(),
            }));
        };
        let next = change.resolve(checks, remove);
        if !has_git && !next.0.is_empty() {
            return Err(Error::usage(
                "pre-commit checks need a Git working tree. Include --git to initialize one.",
            ));
        }
        for (check, label) in CHECKS {
            let action = match (checks.has(*check), next.has(*check)) {
                (true, true) => "Keep",
                (true, false) => "Remove",
                (false, true) => "Add",
                (false, false) => continue,
            };
            notes.push((action, format!("Pre-commit  {label}")));
        }
        if checks.names() == next.names() {
            return Ok(None);
        }
        Ok(Some(Edit { before: self, next }))
    }
}

pub(super) struct Edit {
    before: Hook,
    next: Checks,
}
impl Edit {
    pub(super) fn apply(&self, root: &Path) -> Result<()> {
        if Hook::inspect(root, Git::Existing)? != self.before {
            return Err(Error::usage(
                "pre-commit hook changed during setup. Left it untouched.",
            ));
        }
        let Hook::Available { prefix, checks } = &self.before else {
            unreachable!("only managed hooks reach installation")
        };
        let path = hook_path(root)?;
        if self.next.0.is_empty() {
            fs::remove_file(path)?;
            return Ok(());
        }
        let contents = script(prefix, &self.next);
        if checks.0.is_empty() {
            fs::create_dir_all(path.parent().unwrap())?;
            crate::cmd::atomic_write::create_atomic(&path, contents.as_bytes())?;
            #[cfg(unix)]
            if let Err(error) =
                fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            {
                if fs::read(&path).is_ok_and(|data| data == contents.as_bytes()) {
                    let _ = fs::remove_file(path);
                }
                return Err(error.into());
            }
        } else {
            crate::cmd::atomic_write::replace_preserving_permissions(&path, contents.as_bytes())?;
        }
        Ok(())
    }
}

#[cfg(feature = "surface")]
pub(super) fn run(checks: &str, prefix: &str) -> crate::exit_code::ExitCode {
    match Checks::parse(checks).and_then(|s| staged::run(s, prefix)) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {}", e.message);
            e.code
        }
    }
}
