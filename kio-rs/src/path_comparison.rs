//! Filesystem and logical path comparison for compiler-owned outputs.

use crate::path_display::DisplayPath;
use std::collections::BTreeSet;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use unicode_normalization::UnicodeNormalization;

/// Resolve existing aliases before interpreting `..`; a missing tail needs no
/// filesystem creation. Leaf symlinks intentionally receive the same conservative
/// alias check as existing parent directories.
pub(crate) fn normalize(path: &Path) -> std::io::Result<PathBuf> {
    resolve_prefixes(path, &mut BTreeSet::new())
}

/// Paths have been normalized, including dangling symlinks. Existing
/// ancestors can give further evidence once a destination has been created.
pub(crate) fn trees_overlap(left: &Path, right: &Path) -> bool {
    fn contains(root: &Path, path: &Path) -> bool {
        path.starts_with(root)
            || file_identity(root).is_some_and(|id| {
                path.ancestors()
                    .any(|parent| file_identity(parent).as_ref() == Some(&id))
            })
    }
    contains(left, right) || contains(right, left)
}

/// Closed source maps have no working directory or filesystem aliases.
/// Preserve leading parents so siblings outside the package stay distinct.
pub(crate) fn logical_path(path: &Path) -> PathBuf {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if result.file_name().is_some() => {
                result.pop();
            }
            Component::ParentDir if result.has_root() => {}
            _ => result.push(part.as_os_str()),
        }
    }
    if result.as_os_str().is_empty() {
        result.push(".");
    }
    result
}

/// Compare normalized paths without reading the caller's filesystem.
pub(crate) fn logical_trees_overlap(left: &Path, right: &Path) -> bool {
    fn contains(root: &Path, path: &Path) -> bool {
        if root.has_root() || path.has_root() || root.file_name().is_some() {
            return path.starts_with(root);
        }
        // A relative root made only of parents contains the package and
        // its descendants, but not arbitrary siblings of those parents.
        let ascents = |p: &Path| {
            p.components()
                .take_while(|c| *c == Component::ParentDir)
                .count()
        };
        ascents(root) >= ascents(path)
    }
    contains(left, right) || contains(right, left)
}

fn resolve_prefixes(path: &Path, following: &mut BTreeSet<PathBuf>) -> std::io::Result<PathBuf> {
    // In particular, a Windows drive-relative prefix can replace the absolute
    // package root when joined; it must not escape absolute-path comparison.
    if !path.is_absolute() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "output does not resolve to an absolute path from the package root",
        ));
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => result.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                result.pop();
            }
            Component::Normal(name) => {
                result.push(name);
                match fs::canonicalize(&result) {
                    Ok(canonical) => result = canonical,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        // A dangling link can become live when an earlier target
                        // creates its referent. Its declared destination is already
                        // known, even though canonicalize cannot follow it yet.
                        match fs::read_link(&result) {
                            Ok(target) => {
                                if !following.insert(result.clone()) {
                                    return Err(std::io::Error::other(
                                        "output path contains a symlink cycle",
                                    ));
                                }
                                let destination = result
                                    .parent()
                                    .expect("a normal component has a parent")
                                    .join(target);
                                let resolved = resolve_prefixes(&destination, following)?;
                                following.remove(&result);
                                result = resolved;
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                            Err(error) => return Err(error),
                        }
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(result)
}

pub(crate) fn portable_key(path: &Path) -> PathBuf {
    let mut key = PathBuf::new();
    for component in path.components() {
        let std::path::Component::Normal(native) = component else {
            key.push(component.as_os_str());
            continue;
        };
        match native.to_str() {
            Some(s) if s.is_ascii() => key.push(s.to_ascii_lowercase()),
            Some(s) => {
                let decomposed = s.nfd().collect::<String>();
                let folded = unicase::UniCase::unicode(decomposed).to_folded_case();
                key.push(folded.nfd().collect::<String>());
            }
            None => key.push(native),
        }
    }
    key
}

#[cfg(any(unix, windows))]
pub(crate) type FileIdentity = file_id::FileId;
#[cfg(not(any(unix, windows)))]
pub(crate) type FileIdentity = PathBuf;

pub(crate) fn file_identity(path: &Path) -> Option<FileIdentity> {
    #[cfg(any(unix, windows))]
    {
        file_id::get_file_id(path).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        fs::canonicalize(path).ok()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EntryComparison {
    Same,
    Distinct,
    Undetermined,
}

/// Compare paths returned by `normalize`. Matching native IDs confirm aliases,
/// including hard links. Some filesystems give different IDs to different
/// access spellings of a single entry. A separating directory entry or a failed
/// lookup supplies independent evidence; Unicode folding describes portability.
pub(crate) fn lookup_normalized_entry(left: &Path, right: &Path) -> io::Result<EntryComparison> {
    if left == right {
        return Ok(EntryComparison::Same);
    }
    let metadata = |path| match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if missing(&error) => Ok(None),
        Err(error) => Err(error),
    };
    match (metadata(left)?, metadata(right)?) {
        (Some(a), Some(b)) => {
            if a.file_type() != b.file_type() || (a.is_file() && a.len() != b.len()) {
                return Ok(EntryComparison::Distinct);
            }
            if let (Some(a), Some(b)) = (file_identity(left), file_identity(right)) {
                if a == b {
                    return Ok(EntryComparison::Same);
                }
            } else if a.is_file() {
                // A directory listing cannot distinguish hard-linked files.
                return Ok(EntryComparison::Undetermined);
            }
        }
        (None, None) => {}
        _ => return Ok(EntryComparison::Distinct),
    }

    // Case-sensitive directories may contain several separate entries with
    // the same folded name. Confirm that the two branches are actually
    // listed, even when the remaining suffixes have not been created.
    let mut parent = PathBuf::new();
    let mut left_components = left.components();
    let mut right_components = right.components();
    while let (Some(a), Some(b)) = (left_components.next(), right_components.next()) {
        if a == b {
            parent.push(a.as_os_str());
            continue;
        }
        let (Component::Normal(a), Component::Normal(b)) = (a, b) else {
            return Ok(EntryComparison::Undetermined);
        };
        let left_branch = parent.join(a);
        let right_branch = parent.join(b);
        if let (Some(a), Some(b)) = (file_identity(&left_branch), file_identity(&right_branch))
            && a == b
        {
            // Different mount points can reach the same directory. Compare
            // the remaining components from that common location.
            return lookup_normalized_entry(
                &left_branch.join(left_components.as_path()),
                &left_branch.join(right_components.as_path()),
            );
        }
        return compare_listed_names(&parent, a, b, None);
    }
    // A strict descendant crosses at least one additional directory entry.
    Ok(EntryComparison::Distinct)
}

/// Unlinking one symlink preserves other links to its referent. Identify
/// the actual directory entry without following the last component.
pub(crate) fn lookup_link_entry(left: &Path, right: &Path) -> io::Result<EntryComparison> {
    let split = |path: &Path| {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a symlink with a parent",
            )
        })?;
        let name = path.file_name().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "expected a symlink name")
        })?;
        Ok::<_, io::Error>((normalize(parent)?, name.to_owned()))
    };
    let (parent, name) = split(left)?;
    let (other_parent, other_name) = split(right)?;
    let target = fs::read_link(left)?;
    if target.as_os_str() != fs::read_link(right)?.as_os_str() {
        return Ok(EntryComparison::Distinct);
    }
    let parents = lookup_normalized_entry(&parent, &other_parent)?;
    if parents != EntryComparison::Same || name == other_name {
        return Ok(parents);
    }
    compare_listed_names(&parent, &name, &other_name, Some(&target))
}

fn compare_listed_names(
    parent: &Path,
    left: &std::ffi::OsStr,
    right: &std::ffi::OsStr,
    link_target: Option<&Path>,
) -> io::Result<EntryComparison> {
    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(error)
            if link_target.is_none()
                && (missing(&error) || error.kind() == io::ErrorKind::PermissionDenied) =>
        {
            return Ok(EntryComparison::Undetermined);
        }
        Err(error) => return Err(error),
    };
    let mut found_left = false;
    let mut found_right = false;
    let mut possible_links = 0;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        found_left |= name == left;
        found_right |= name == right;
        if found_left && found_right {
            return Ok(EntryComparison::Distinct);
        }
        if let Some(target) = link_target
            && entry.file_type()?.is_symlink()
            && fs::read_link(entry.path())?.as_os_str() == target.as_os_str()
        {
            possible_links += 1;
        }
    }
    // Both access spellings resolved as links with this exact stored target.
    // If just one listed link has it, both lookups selected that entry.
    if possible_links == 1 {
        Ok(EntryComparison::Same)
    } else {
        Ok(EntryComparison::Undetermined)
    }
}

fn missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// A short-lived token placed only in a selected output directory. Reading
/// the token back through an input ancestor asks the filesystem whether those
/// directory paths name the same location.
pub(crate) struct DirectoryClaims {
    name: String,
    tag: [u8; 8],
    count: usize,
    paths: Vec<PathBuf>,
}

pub(crate) enum ClaimPlacement {
    Placed,
    Occupied(usize),
    Unavailable(io::Error),
}

impl DirectoryClaims {
    /// Skip existing names before placing a token. Permission failures are
    /// reported at the operation that places or looks up the token.
    pub(crate) fn new(watched: &BTreeSet<&Path>, count: usize) -> Result<Self, String> {
        static SEQUENCE: AtomicU32 = AtomicU32::new(0);
        loop {
            let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let n = pid.wrapping_add(sequence) & 0x0fff_ffff;
            let name = format!("k{n:07x}.tmp");
            let mut occupied = false;
            for dir in watched {
                let path = dir.join(&name);
                match fs::symlink_metadata(&path) {
                    Ok(_) => {
                        occupied = true;
                        break;
                    }
                    Err(error) => {
                        if !missing(&error) && error.kind() != io::ErrorKind::PermissionDenied {
                            return Err(format!(
                                "cannot inspect output claim path `{}`: {error}",
                                DisplayPath(&path)
                            ));
                        }
                    }
                }
            }
            if !occupied {
                let tag = RandomState::new().hash_one((pid, sequence)).to_le_bytes();
                return Ok(Self {
                    name,
                    tag,
                    count,
                    paths: Vec::new(),
                });
            }
        }
    }

    pub(crate) fn place(&mut self, dir: &Path, id: usize) -> Result<ClaimPlacement, String> {
        debug_assert!(id < self.count);
        let path = dir.join(&self.name);
        match fs::File::create_new(&path) {
            Ok(mut file) => {
                self.paths.push(path.clone());
                file.write_all(&self.tag)
                    .and_then(|()| file.write_all(&id.to_le_bytes()))
                    .map_err(|error| {
                        format!(
                            "cannot write output claim at `{}`: {error}",
                            DisplayPath(&path)
                        )
                    })?;
                Ok(ClaimPlacement::Placed)
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => self
                .owner(dir)?
                .map(ClaimPlacement::Occupied)
                .ok_or_else(|| {
                    format!(
                        "output claim at `{}` changed during comparison",
                        DisplayPath(&path)
                    )
                }),
            Err(error) => Ok(ClaimPlacement::Unavailable(error)),
        }
    }

    pub(crate) fn owner(&self, dir: &Path) -> Result<Option<usize>, String> {
        let path = dir.join(&self.name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => (),
            Ok(_) => {
                return Err(format!(
                    "unexpected output claim at `{}`",
                    DisplayPath(&path)
                ));
            }
            Err(error) if missing(&error) => return Ok(None),
            Err(error) => {
                return Err(format!(
                    "cannot inspect output claim `{}`: {error}",
                    DisplayPath(&path)
                ));
            }
        };
        let mut file = fs::File::open(&path).map_err(|error| {
            format!("cannot open output claim `{}`: {error}", DisplayPath(&path))
        })?;
        let mut tag = [0; 8];
        let mut bytes = 0usize.to_le_bytes();
        file.read_exact(&mut tag)
            .and_then(|()| file.read_exact(&mut bytes))
            .map_err(|error| {
                format!("cannot read output claim `{}`: {error}", DisplayPath(&path))
            })?;
        let id = usize::from_le_bytes(bytes);
        if tag != self.tag || id >= self.count {
            return Err(format!(
                "unexpected output claim at `{}`",
                DisplayPath(&path)
            ));
        }
        Ok(Some(id))
    }

    pub(crate) fn clear(&mut self) -> io::Result<()> {
        while let Some(path) = self.paths.last() {
            fs::remove_file(path)?;
            self.paths.pop();
        }
        Ok(())
    }
}

impl Drop for DirectoryClaims {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_trees_resolve_parents_without_aliasing_siblings() {
        for (left, right, overlap) in [
            (".", "out", true),
            ("book/..", "../out", false),
            ("..", "out", true),
            ("..", "../out", true),
            ("..", "../../out", false),
            ("../../book", "../book", false),
            ("../src/../out", "../out/pages", true),
            ("../out", "../outside", false),
        ] {
            let a = logical_path(Path::new(left));
            let b = logical_path(Path::new(right));
            assert_eq!(logical_trees_overlap(&a, &b), overlap, "{left} and {right}");
            assert_eq!(logical_trees_overlap(&b, &a), overlap, "{right} and {left}");
        }
    }

    fn lookup_entry(left: &Path, right: &Path) -> io::Result<EntryComparison> {
        lookup_normalized_entry(&normalize(left)?, &normalize(right)?)
    }

    #[test]
    fn read_only_lookup_keeps_missing_folded_names_undetermined() {
        let work = tempfile::tempdir().unwrap();
        let lower = work.path().join("out");
        let upper = work.path().join("OUT");
        assert_eq!(lookup_entry(&lower, &lower).unwrap(), EntryComparison::Same);
        assert_eq!(
            lookup_entry(&lower, &upper).unwrap(),
            EntryComparison::Undetermined,
        );
        assert_eq!(fs::read_dir(work.path()).unwrap().count(), 0);

        fs::create_dir(&lower).unwrap();
        if upper.exists() {
            assert_ne!(
                lookup_entry(&lower, &upper).unwrap(),
                EntryComparison::Distinct
            );
        } else {
            assert_eq!(
                lookup_entry(&lower, &upper).unwrap(),
                EntryComparison::Distinct
            );
            fs::create_dir(&upper).unwrap();
            assert_eq!(
                lookup_entry(&lower, &upper).unwrap(),
                EntryComparison::Distinct
            );
        }
        let other = work.path().join("elsewhere");
        fs::create_dir(&other).unwrap();
        assert_eq!(
            lookup_entry(&lower.join("missing"), &other.join("missing")).unwrap(),
            EntryComparison::Distinct,
        );
    }

    #[cfg(unix)]
    #[test]
    fn native_lookup_and_claims_agree_on_linked_and_separate_directories() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let first = work.path().join("first");
        let second = work.path().join("second");
        let link = work.path().join("alias");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        symlink(&first, &link).unwrap();
        assert_eq!(lookup_entry(&first, &link).unwrap(), EntryComparison::Same);
        assert_eq!(
            lookup_entry(&first, &second).unwrap(),
            EntryComparison::Distinct
        );
        let watched = BTreeSet::from([first.as_path(), second.as_path(), link.as_path()]);
        let mut claims = DirectoryClaims::new(&watched, 2).unwrap();
        assert!(matches!(
            claims.place(&first, 0).unwrap(),
            ClaimPlacement::Placed
        ));
        assert_eq!(claims.owner(&link).unwrap(), Some(0));
        assert!(matches!(
            claims.place(&link, 1).unwrap(),
            ClaimPlacement::Occupied(0)
        ));
        assert_eq!(claims.owner(&second).unwrap(), None);
        claims.clear().unwrap();
        assert_eq!(fs::read_dir(first).unwrap().count(), 0);
        assert_eq!(fs::read_dir(second).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn unlink_compares_link_names_but_writing_compares_the_referent() {
        use std::os::unix::fs::symlink;
        let work = tempfile::tempdir().unwrap();
        let directory = work.path().join("project");
        fs::create_dir(&directory).unwrap();
        let target = work.path().join("provider");
        fs::write(&target, b"preserve").unwrap();
        let one = directory.join("one");
        let two = directory.join("two");
        symlink(&target, &one).unwrap();
        symlink(&target, &two).unwrap();
        assert_eq!(lookup_entry(&one, &two).unwrap(), EntryComparison::Same);
        assert_eq!(
            lookup_link_entry(&one, &two).unwrap(),
            EntryComparison::Distinct
        );
        let through_parent = directory.join("../project/one");
        assert_eq!(
            lookup_link_entry(&one, &through_parent).unwrap(),
            EntryComparison::Same
        );
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn native_file_identity_confirms_hard_linked_sources() {
        let work = tempfile::tempdir().unwrap();
        let input = work.path().join("input.kio");
        let output = work.path().join("output.kio");
        fs::write(&input, b"mod input;").unwrap();
        fs::hard_link(&input, &output).unwrap();
        assert_eq!(
            lookup_entry(&input, &output).unwrap(),
            EntryComparison::Same
        );
    }

    #[test]
    fn portable_components_use_canonical_caseless_matching() {
        let cases = [
            ("Straße", "STRASSE"),
            ("\u{A7CE}", "\u{A7CF}"),
            ("Étage", "E\u{301}tage"),
            ("Ὀδυσσεύς", "ὀΔΥΣΣΕΎΣ"),
        ];
        for (a, b) in cases {
            assert_eq!(portable_key(Path::new(a)), portable_key(Path::new(b)));
        }
        assert_ne!(portable_key(Path::new("①")), portable_key(Path::new("1")));
        assert!(!portable_key(Path::new("OUTER")).starts_with(portable_key(Path::new("out"))));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let name = std::ffi::OsStr::from_bytes(b"R\xff");
            assert_eq!(portable_key(Path::new(name)), Path::new(name));
            assert_ne!(portable_key(Path::new(name)), portable_key(Path::new("R�")));
        }
    }
}
