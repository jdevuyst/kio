//! Inventory complete units of eviction. The command accepts selectors
//! from this inventory and never turns a supplied name into a path.
use crate::cache::{
    gc::{self, CacheFamily},
    metadata::{self, Marker},
};
use crate::git_dep::store;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(super) struct Entry {
    pub path: PathBuf,
    pub bytes: u64,
    pub last: u64,
    pub stale: bool,
    pub eligible: bool,
    pub stamp: Option<PathBuf>,
}

pub(super) struct Row {
    pub name: String,
    pub full: String,
    pub description: String,
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub marked: bool,
    pub last: Option<u64>,
}

impl Row {
    fn new(name: String, description: impl Into<String>, dir: PathBuf) -> Self {
        Self {
            full: name.clone(),
            name,
            description: description.into(),
            dir,
            entries: Vec::new(),
            marked: false,
            last: None,
        }
    }

    pub fn bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.bytes).sum()
    }

    pub fn reclaimable(&self) -> u64 {
        self.entries
            .iter()
            .filter(|e| e.stale)
            .map(|e| e.bytes)
            .sum()
    }
}

#[derive(Default)]
pub(super) struct Inventory {
    pub rows: Vec<Row>,
    pub other: Vec<(PathBuf, u64)>,
    pub next: Option<u64>,
    pub previous: Option<u64>,
}

fn children(path: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Ok(meta) if !meta.is_dir() => {
            return Err(io::Error::other("expected a real cache directory"));
        }
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

fn size(path: &Path) -> io::Result<u64> {
    let mut pending = vec![path.to_owned()];
    let mut bytes = 0;
    while let Some(path) = pending.pop() {
        let meta = path.symlink_metadata()?;
        if meta.is_dir() {
            for entry in fs::read_dir(path)? {
                pending.push(entry?.path());
            }
        } else {
            bytes += meta.len();
        }
    }
    Ok(bytes)
}

fn valid_name(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
}

impl Inventory {
    fn unrelated(&mut self, path: PathBuf) -> io::Result<()> {
        self.other.push((path.clone(), size(&path)?));
        Ok(())
    }

    pub fn package(
        root: &Path,
        now: u64,
        age: Option<u64>,
        names: &[String],
        path_only: bool,
    ) -> io::Result<Self> {
        let mut inventory = Inventory::default();
        let state = gc::history(root).map_err(io::Error::other)?;
        inventory.previous = state.previous();
        inventory.next = state.next();
        let whole = names.iter().any(|s| s == "pkg");
        for entry in children(root)? {
            let path = entry.path();
            if !whole
                && !names.iter().any(|s| {
                    s.strip_prefix("pkg/")
                        .is_some_and(|n| entry.file_name() == n)
                })
            {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                inventory.unrelated(path)?;
                continue;
            };
            let kind = entry.file_type()?;
            if (kind.is_dir() && name == ".gc")
                || (kind.is_file() && matches!(name, ".kio-generated" | ".gitignore"))
            {
                continue;
            }
            if !kind.is_dir() || !valid_name(name) {
                inventory.unrelated(path)?;
                continue;
            }
            let marker = Marker::read(&path)?;
            let family = CacheFamily::all()
                .iter()
                .copied()
                .find(|f| f.name() == name);
            let retired = gc::retired_cache(root, name)?;
            let title = if let Some(marker) = &marker {
                marker.description.clone()
            } else if let Some(family) = family {
                family.description().to_owned()
            } else if retired {
                "Retired compiler cache".to_owned()
            } else {
                inventory.unrelated(path)?;
                continue;
            };
            let mut row = Row::new(format!("pkg/{name}"), title, path.clone());
            row.marked = marker.is_some();
            if path_only && (row.marked || retired) {
                inventory.rows.push(row);
                continue;
            }
            row.last = state.last(name);
            let cutoff = match age {
                Some(age) => now.saturating_sub(age),
                None => row.last.unwrap_or(now).saturating_sub(gc::RETENTION_SECS),
            };
            if let Some(family) = family
                && marker.as_ref().is_none_or(|m| m.supports(family))
            {
                inventory.scan_entries(root, &mut row, family, cutoff, now)?;
            } else {
                // Only explicit clearing can dispose of an unknown layout.
                row.entries.push(Entry {
                    bytes: size(&path)?,
                    path,
                    last: row.last.unwrap_or(now),
                    stale: retired,
                    eligible: retired,
                    stamp: None,
                });
            }
            if row.marked || !row.entries.is_empty() {
                inventory.rows.push(row);
            }
        }
        Ok(inventory)
    }

    fn scan_entries(
        &mut self,
        root: &Path,
        row: &mut Row,
        family: CacheFamily,
        cutoff: u64,
        now: u64,
    ) -> io::Result<()> {
        let artifacts = family == CacheFamily::Artifacts;
        let mut pending = vec![row.dir.clone()];
        while let Some(dir) = pending.pop() {
            for item in children(&dir)? {
                let path = item.path();
                let kind = item.file_type()?;
                if dir == row.dir && item.file_name() == metadata::FILE {
                    continue;
                }
                if kind.is_dir() && (!artifacts || dir == row.dir) {
                    pending.push(path);
                    continue;
                }
                if (artifacts && !kind.is_dir()) || (!artifacts && !kind.is_file()) {
                    self.unrelated(path)?;
                    continue;
                }
                let header = if artifacts {
                    path.join("manifest.txt")
                } else {
                    path.clone()
                };
                if !row.marked && !metadata::legacy(&header, family)? {
                    self.unrelated(path)?;
                    continue;
                }
                let rel = path
                    .strip_prefix(&row.dir)
                    .expect("walked below cache directory");
                let last = gc::entry_access_secs(root, family, rel)
                    .or_else(|| gc::modified_secs(&header))
                    .or_else(|| gc::modified_secs(&path))
                    .unwrap_or(now);
                let temp = gc::is_temp_path(&path);
                let eligible = !temp || now.saturating_sub(last) > gc::TEMP_ENTRY_GRACE_SECS;
                let stale = eligible && (temp || last < cutoff);
                row.entries.push(Entry {
                    bytes: size(&path)?,
                    path: path.clone(),
                    last,
                    stale,
                    eligible,
                    stamp: gc::access_marker_path(root, family, rel),
                });
            }
        }
        Ok(())
    }

    pub fn downloads(
        root: &Path,
        now: u64,
        age: Option<u64>,
        names: &[String],
        path_only: bool,
    ) -> io::Result<Self> {
        let mut inventory = Self::default();
        let cutoff = now.saturating_sub(age.unwrap_or(30 * 86400));
        let whole = names.iter().any(|s| s == "dep");
        let entries = children(root)?;
        let keys = store::keys(root)?;
        for id in entries {
            let name = id.file_name().to_string_lossy().into_owned();
            if !valid_name(&name) || !keys.contains(&name) {
                if whole {
                    inventory.unrelated(id.path())?;
                }
                continue;
            }
            let short = store::abbreviate(&name, &keys);
            if !whole
                && !names.iter().any(|s| {
                    s.starts_with("dep/")
                        && s.split('/')
                            .nth(2)
                            .is_none_or(|part| part.starts_with(short) && name.starts_with(part))
                })
            {
                continue;
            }
            let members = children(&id.path())?;
            let revisions: Vec<String> = members
                .iter()
                .filter_map(|member| {
                    let sha = member.file_name().into_string().ok()?;
                    (matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()))
                        .then_some(sha)
                })
                .collect();
            for member in members {
                let path = member.path();
                if !member.file_type()?.is_dir() {
                    if whole {
                        inventory.unrelated(path)?;
                    }
                    continue;
                }
                let key = member.file_name().to_string_lossy().into_owned();
                let (selector, full, description, stamp) = if key == "repo.git" {
                    if !whole && !names.iter().any(|s| s.split('/').nth(1) == Some("repo")) {
                        continue;
                    }
                    store::verify(root, &name)?;
                    (
                        format!("dep/repo/{short}"),
                        format!("dep/repo/{name}"),
                        "Git repository",
                        path.join(".kio-last-use"),
                    )
                } else if revisions.contains(&key) {
                    let marker = path.join(crate::git_dep::CHECKOUT_COMPLETE_SENTINEL);
                    if !marker
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() == 0)
                    {
                        if whole {
                            inventory.unrelated(path)?;
                        }
                        continue;
                    }
                    let mut end = 7;
                    while end < key.len()
                        && revisions
                            .iter()
                            .any(|s| s != &key && s.starts_with(&key[..end]))
                    {
                        end += 1;
                    }
                    (
                        format!("dep/checkout/{short}/{}", &key[..end]),
                        format!("dep/checkout/{name}/{key}"),
                        "Extracted revision",
                        marker,
                    )
                } else {
                    if whole {
                        inventory.unrelated(path)?;
                    }
                    continue;
                };
                let mut row = Row::new(selector, description, path.clone());
                row.full = full;
                if !names.iter().any(|s| super::matches_row(s, &row)) {
                    continue;
                }
                if path_only {
                    inventory.rows.push(row);
                    continue;
                }
                let last = if stamp.symlink_metadata().is_ok_and(|m| m.is_file()) {
                    gc::modified_secs(&stamp)
                } else {
                    gc::modified_secs(&path)
                }
                .unwrap_or(now);
                row.last = Some(last);
                row.entries.push(Entry {
                    bytes: size(&path)?,
                    path,
                    last,
                    eligible: true,
                    stale: last < cutoff,
                    stamp: None,
                });
                inventory.rows.push(row);
            }
        }
        inventory.rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(inventory)
    }
}
