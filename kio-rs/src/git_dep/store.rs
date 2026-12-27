//! The Git store is shared by package dependencies and read-only catalogs.
//! The basename is a hint. Only the complete URL digest identifies the source.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{cache_home, url_hash};

pub(crate) fn key(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap().trim_end_matches('/');
    let name = clean.rsplit(['/', ':']).next().unwrap_or_default();
    let name = name.strip_suffix(".git").unwrap_or(name);
    let safe = name
        .bytes()
        .take(40)
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_' | b'.'))
        .map(|ch| char::from(ch.to_ascii_lowercase()))
        .collect::<String>();
    let safe = safe.trim_matches(['-', '.', '_']);
    let prefix = if safe.is_empty() || name.contains('@') {
        "repo"
    } else {
        safe
    };
    format!("{prefix}-{}", url_hash(url))
}

pub(crate) fn root() -> io::Result<PathBuf> {
    let base = cache_home().filter(|p| p.is_absolute()).ok_or_else(|| {
        io::Error::other("set KIO_CACHE_HOME to an absolute directory for Git downloads")
    })?;
    Ok(base.join("git-deps"))
}

/// Only a store already on disk needs protection from unrelated writes.
/// In particular a local fetch must not require a Git cache to exist.
pub(crate) fn existing_root() -> Option<PathBuf> {
    root().ok().filter(|p| p.symlink_metadata().is_ok())
}

/// The cache home is user-selected. Its managed subdirectories must
/// be real directories for both acquisition and cache inspection.
pub(crate) fn repository_paths(base: &Path, url: &str) -> io::Result<(PathBuf, PathBuf)> {
    let repo = base.join(key(url));
    let mirror = repo.join("repo.git");
    for dir in [base, &repo, &mirror] {
        crate::path_comparison::check_destination_directory(dir)?;
    }
    Ok((repo, mirror))
}

pub(crate) fn keys(base: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(base) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if let Some((_, digest)) = id.rsplit_once('-')
            && digest.len() == 64
            && digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            ids.push(id);
        }
    }
    Ok(ids)
}

pub(crate) fn selector(base: &Path, url: &str) -> io::Result<String> {
    let id = key(url);
    let others = keys(base)?;
    Ok(format!("dep/repo/{}", abbreviate(&id, &others)))
}

pub(crate) fn abbreviate<'a>(id: &'a str, others: &[String]) -> &'a str {
    let mut end = id.len() - 56;
    while end < id.len() && others.iter().any(|k| k != id && k.starts_with(&id[..end])) {
        end += 1;
    }
    &id[..end]
}

/// Resolve only directories from the inventory. Never join user input onto
/// a cache path or trust a name without checking the repository it contains.
pub(crate) fn resolve(base: &Path, prefix: &str) -> io::Result<PathBuf> {
    let Some((_, hash)) = prefix.rsplit_once('-') else {
        return Err(io::Error::other("expected a repository name and digest"));
    };
    if hash.len() < 8 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::other(
            "expected at least eight hexadecimal digest digits",
        ));
    }
    let matches: Vec<_> = keys(base)?
        .into_iter()
        .filter(|k| k.starts_with(prefix))
        .collect();
    let [id] = matches.as_slice() else {
        return Err(io::Error::other(if matches.is_empty() {
            "repository not found"
        } else {
            "ambiguous repository name"
        }));
    };
    verify(base, id)
}

pub(crate) fn verify(base: &Path, id: &str) -> io::Result<PathBuf> {
    let dir = base.join(id).join("repo.git");
    if !dir.symlink_metadata()?.is_dir() || !dir.join("config").symlink_metadata()?.is_file() {
        return Err(io::Error::other("expected a cached Git repository"));
    }
    let url = super::run_git_stdout(
        &dir,
        ["config", "--file", "config", "--get", "remote.origin.url"],
    )
    .map_err(|_| io::Error::other("cannot identify the cached Git repository"))?;
    if key(url.trim_end()) != id || !dir.join("HEAD").symlink_metadata()?.is_file() {
        return Err(io::Error::other("cached Git repository identity mismatch"));
    }
    Ok(dir)
}

pub(super) fn touch_checkout(repo: &Path, checkout: &Path) {
    // Missing or read-only bookkeeping must not invalidate an existing pin.
    let marker = checkout.join(super::CHECKOUT_COMPLETE_SENTINEL);
    if super::is_complete_checkout(checkout)
        && let Ok(file) = fs::File::options().write(true).open(marker)
    {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
    if repo.is_dir() {
        let _ = record_use(repo);
    }
}

pub(crate) fn record_use(dir: &Path) -> io::Result<()> {
    // A repository and its extracted revisions can be collected independently.
    // Using a revision also counts as using the repository.
    let dir_metadata = dir.symlink_metadata()?;
    if !dir_metadata.is_dir() {
        return Err(io::Error::other("expected a Git cache directory"));
    }
    let path = dir.join(".kio-last-use");
    match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => fs::File::options()
            .write(true)
            .open(path)?
            .set_modified(std::time::SystemTime::now()),
        Ok(_) => Err(io::Error::other("invalid last-use marker")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => fs::File::create_new(path).map(|_| ()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selectors_extend_colliding_prefixes_and_do_not_accept_paths() {
        let d = tempfile::tempdir().unwrap();
        let url = "https://example.invalid/org/maps.git";
        let id = key(url);
        assert!(id.starts_with("maps-"));
        assert_ne!(id, key("https://example.invalid/other/maps.git"));
        assert_eq!(
            selector(d.path(), url).unwrap(),
            format!("dep/repo/{}", &id[..13])
        );
        let mut collision = id.clone();
        collision.replace_range(13..14, if &id[13..14] == "0" { "1" } else { "0" });
        for name in [id.as_str(), &collision] {
            fs::create_dir(d.path().join(name)).unwrap();
        }
        assert_eq!(
            selector(d.path(), url).unwrap(),
            format!("dep/repo/{}", &id[..14])
        );
        assert!(resolve(d.path(), &id[..13]).is_err());
        assert!(resolve(d.path(), "../maps-12345678").is_err());
    }
}
