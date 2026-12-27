//! Read a single validated revision. The catalog's refresh clock is
//! independent of the repository's last use for space reclamation.

use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{BTreeMap, Error, Result, Template, malformed};
use crate::cmd::atomic_write;
use crate::git_dep::store;
use serde::{Deserialize, Serialize};

const URL: &str = "https://github.com/github/choosealicense.com.git";
const DAY: u64 = 86400;
const STATE: &str = "kio-catalog.json";

#[derive(Serialize, Deserialize)]
struct Revision {
    commit: String,
    refreshed: u64,
    attempted: u64,
}

impl Revision {
    fn due(&self, now: u64) -> bool {
        now.saturating_sub(self.refreshed) >= 30 * DAY && now.saturating_sub(self.attempted) >= DAY
    }
}

pub(super) struct Catalog {
    pub templates: BTreeMap<String, Template>,
    revision: Revision,
    selector: Option<String>,
}

impl Catalog {
    pub fn source(&self, name: &str) -> String {
        format!(
            "https://github.com/github/choosealicense.com/{}/{}/{name}",
            if name == "_licenses" { "tree" } else { "blob" },
            self.revision.commit
        )
    }

    pub fn refresh_command(&self) -> Option<String> {
        self.selector
            .as_ref()
            .map(|id| format!("To download a fresh catalog next time, run `kio cache clear {id}`."))
    }

    fn read(dir: &Path, revision: Revision) -> Result<Self> {
        let commit = &revision.commit;
        if !matches!(commit.len(), 40 | 64) || !commit.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(malformed());
        }
        let output = git(dir)
            // Git can apply checkout line endings even to a tar archive.
            .args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"])
            .args(["archive", "--format=tar", commit, "--", "_licenses"])
            .output()?;
        if !output.status.success() {
            return Err(malformed());
        }
        let mut templates = BTreeMap::new();
        let mut archive = tar::Archive::new(&output.stdout[..]);
        for entry in archive.entries()? {
            let mut entry = entry?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let file = entry.path()?.into_owned();
            if file.parent() != Some(Path::new("_licenses"))
                || file.extension().is_none_or(|x| x != "txt")
            {
                continue;
            }
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(malformed)?;
            if !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
                || entry.size() > 1024 * 1024
            {
                return Err(malformed());
            }
            let mut text = String::new();
            entry.read_to_string(&mut text)?;
            if let Some(template) = Template::parse(name, &text)?
                && templates
                    .insert(template.id.to_ascii_lowercase(), template)
                    .is_some()
            {
                return Err(malformed());
            }
        }
        if templates.is_empty() {
            return Err(malformed());
        }
        Ok(Self {
            templates,
            revision,
            selector: None,
        })
    }
}

fn git(dir: &Path) -> Command {
    let mut command = super::super::project::git(dir);
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_HTTP_LOW_SPEED_LIMIT", "1")
        .env("GIT_HTTP_LOW_SPEED_TIME", "8")
        .args([
            "-c",
            "credential.interactive=false",
            "-c",
            "core.hooksPath=",
        ]);
    command
}

fn transfer(command: &mut Command) -> Result<()> {
    let start = Instant::now();
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            Error::io(format!(
                "license downloads require Git. Cannot start git: {e}"
            ))
        })?;
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(Error::io("Git could not download the license catalog"))
            };
        }
        if start.elapsed() >= Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::io("license download timed out"));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn inspect(dir: &Path, reference: &str, now: u64) -> Result<Catalog> {
    let output = git(dir)
        .args(["rev-parse", "--verify", reference])
        .output()?;
    if !output.status.success() {
        return Err(malformed());
    }
    let commit = String::from_utf8(output.stdout)
        .map_err(|_| malformed())?
        .trim()
        .to_owned();
    Catalog::read(
        dir,
        Revision {
            commit,
            refreshed: now,
            attempted: now,
        },
    )
}

use super::super::files::Stage;

impl Stage {
    fn clone_and_read(&self, url: &str, now: u64) -> Result<Catalog> {
        transfer(git(&self.0).args([
            "clone",
            "--mirror",
            "--quiet",
            "--end-of-options",
            url,
            "repo.git",
        ]))?;
        inspect(&self.0.join("repo.git"), "HEAD", now)
    }
}

pub(super) fn load(dry_run: bool) -> Result<Catalog> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::io("invalid system time"))?
        .as_secs();
    load_at(&store::root()?, URL, now, dry_run)
}

fn save(dir: &Path, catalog: &Catalog) -> Result<()> {
    let bytes =
        serde_json::to_vec(&catalog.revision).expect("simple license metadata is serializable");
    atomic_write::write_atomic(&dir.join(STATE), &bytes)?;
    Ok(())
}

fn load_at(base: &Path, url: &str, now: u64, dry_run: bool) -> Result<Catalog> {
    let (parent, repo) = store::repository_paths(base, url)?;
    if !dry_run {
        crate::output_layout::Layout::validate_downloads(None, base).map_err(Error::io)?;
    }
    let parent = parent.as_path();
    let mut refresh_lock = None;
    let mut cached = match repo.symlink_metadata() {
        Ok(m) if m.is_dir() => {
            let id = store::key(url);
            store::resolve(base, &id)?;
            let meta = repo.join(STATE);
            match meta.symlink_metadata() {
                Ok(m) if m.is_file() => {
                    let read = || {
                        serde_json::from_slice::<Revision>(&fs::read(&meta)?)
                            .map_err(|_| malformed())
                    };
                    let mut revision = read()?;
                    if !dry_run && revision.due(now) {
                        let lock = fs::File::options()
                            .create(true)
                            .truncate(false)
                            .write(true)
                            .open(repo.join("kio-catalog.lock"))?;
                        // Re-read after acquiring the lock. Another caller may have
                        // refreshed while we were deciding whether the mirror was due.
                        lock.lock()?;
                        revision = read()?;
                        refresh_lock = Some(lock);
                    }
                    Some(Catalog::read(&repo, revision)?)
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // A regular dependency may already have populated this mirror.
                    let catalog = inspect(&repo, "HEAD", now)?;
                    if !dry_run {
                        save(&repo, &catalog)?;
                    }
                    Some(catalog)
                }
                _ => return Err(malformed()),
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        _ => {
            return Err(Error::io(
                "expected a bare repository for the license catalog",
            ));
        }
    };
    let stale = cached.as_ref().is_some_and(|c| c.revision.due(now));
    if cached.is_none() || stale {
        let refresh = || -> Result<Catalog> {
            if dry_run {
                return Stage::new(&std::env::temp_dir(), "catalog")?.clone_and_read(url, now);
            }
            if stale {
                transfer(git(&repo).args([
                    "fetch",
                    "--quiet",
                    "--no-tags",
                    "--no-auto-maintenance",
                    url,
                    "+HEAD:refs/kio/next-catalog",
                ]))?;
                let next = inspect(&repo, "refs/kio/next-catalog", now)?;
                let updated = git(&repo)
                    .args([
                        "update-ref",
                        "refs/kio/validated-catalog",
                        &next.revision.commit,
                    ])
                    .output()?;
                if !updated.status.success() {
                    return Err(Error::io(
                        "could not retain the new license catalog revision",
                    ));
                }
                save(&repo, &next)?;
                Ok(next)
            } else {
                let stage = Stage::new(parent, "catalog")?;
                let next = stage.clone_and_read(url, now)?;
                let staged = stage.0.join("repo.git");
                save(&staged, &next)?;
                fs::rename(staged, &repo)?;
                Ok(next)
            }
        };
        match crate::cmd::progress::during("Downloading license catalog", refresh) {
            Ok(next) => cached = Some(next),
            Err(error) => {
                if let Some(old) = &mut cached {
                    if !dry_run {
                        old.revision.attempted = now;
                        save(&repo, old)?;
                    }
                    eprintln!("warning: {}", error.message);
                } else {
                    return Err(error);
                }
            }
        }
    }
    drop(refresh_lock);
    let mut catalog = cached.expect("a first download must succeed");
    let age = now.saturating_sub(catalog.revision.refreshed) / DAY;
    if age >= 30 {
        eprintln!("warning: license refresh failed. Using the cached catalog from {age} days ago.");
    }
    if !dry_run {
        store::record_use(&repo)?;
    }
    if repo.is_dir() {
        catalog.selector = Some(store::selector(base, url)?);
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn publish(root: &Path, body: &str) {
        fs::create_dir_all(root.join("_licenses")).unwrap();
        fs::write(root.join("_licenses/example.txt"), body).unwrap();
        for args in [
            &["init", "--quiet"][..],
            &["add", "_licenses"],
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "catalog",
            ],
        ] {
            let output = git(root)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", root.join("unused"))
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn catalog_read_preserves_committed_line_endings_with_autocrlf() {
        let dir = tempfile::tempdir().unwrap();
        publish(
            dir.path(),
            "---\nspdx-id: T\ntitle: Test\nhidden: false\n---\n\nOne\nTwo\n",
        );
        let config = git(dir.path())
            .args(["config", "--local", "core.autocrlf", "true"])
            .output()
            .unwrap();
        assert!(config.status.success());
        let catalog = inspect(dir.path(), "HEAD", 0).unwrap();
        assert_eq!(catalog.templates["t"].body, "One\nTwo\n");
    }

    #[cfg(unix)]
    #[test]
    fn catalog_rejects_a_linked_download_store() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("licenses");
        publish(
            &source,
            "---\nspdx-id: T\ntitle: Test\nhidden: false\n---\n\nOne\n",
        );
        let target = dir.path().join("other");
        fs::create_dir(&target).unwrap();
        let cache = dir.path().join("git-deps");
        std::os::unix::fs::symlink(&target, &cache).unwrap();
        assert!(load_at(&cache, source.to_str().unwrap(), DAY, false).is_err());
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }

    #[test]
    fn offline_use_and_failed_refresh_never_advance_the_success_clock() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("licenses");
        let cache = dir.path().join("cache");
        let url = source.to_str().unwrap();
        let (_, repo) = store::repository_paths(&cache, url).unwrap();
        let snapshot = |day: u64, dry_run| load_at(&cache, url, day * DAY, dry_run);
        assert!(snapshot(0, false).is_err());
        assert!(!repo.exists());
        let initial = "---\nspdx-id: T\ntitle: Test\nhidden: false\n---\n\nVersion one\n";
        publish(&source, initial);
        let first = snapshot(1, true).unwrap();
        assert!(!repo.exists());
        let one = first.revision.commit;
        assert_eq!(snapshot(1, false).unwrap().revision.commit, one);
        publish(&source, &initial.replace("one", "two"));
        assert_eq!(snapshot(30, false).unwrap().revision.commit, one);
        let metadata = repo.join(STATE);
        let before = fs::read(&metadata).unwrap();
        let two = snapshot(31, true).unwrap().revision.commit;
        assert_ne!(two, one);
        assert_eq!(fs::read(&metadata).unwrap(), before);
        let updated = snapshot(31, false).unwrap();
        assert_eq!(updated.revision.commit, two);
        assert_eq!(updated.templates["t"].body, "Version two\n");
        publish(&source, "malformed");
        let old = snapshot(61, false).unwrap();
        assert_eq!(old.revision.commit, two);
        assert_eq!(old.revision.refreshed, 31 * DAY);
        assert_eq!(old.revision.attempted, 61 * DAY);
        let away = dir.path().join("offline");
        fs::rename(&source, &away).unwrap();
        let offline = snapshot(62, false).unwrap();
        assert_eq!(offline.revision.commit, two);
        assert_eq!(offline.revision.attempted, 62 * DAY);
        fs::rename(&away, &source).unwrap();
        publish(&source, &initial.replace("one", "three"));
        assert_eq!(snapshot(62, false).unwrap().revision.commit, two);
        assert_eq!(
            snapshot(63, false).unwrap().templates["t"].body,
            "Version three\n"
        );
    }
}
