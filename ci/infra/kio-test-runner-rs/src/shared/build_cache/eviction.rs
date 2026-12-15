//! One eviction rule for runner writes, cleanup previews and actual cleanup.
use super::schema;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, PartialEq, Eq)]
struct LruEntry {
    path: PathBuf,
    artifact: PathBuf,
    bytes: u64,
    used: std::time::SystemTime,
}

#[derive(Default)]
pub struct Sweep {
    pub matched_bytes: u128,
    pub reclaimed_bytes: u128,
    pub entries: usize,
    pub skipped: usize,
}

/// A runner sweeps its own partition after publication. Manual cleanup
/// visits the same partitions independently, with no protected output.
pub fn sweep(
    root: &Path,
    kind: &str,
    max_bytes: u64,
    protected: Option<&Path>,
    preview: bool,
) -> Sweep {
    let mut entries = Vec::new();
    let mut report = Sweep::default();
    if !directory(root) || !directory(&root.join(kind)) {
        return report;
    }
    collect_subtree(
        &root.join(kind).join(schema::CACHE_SCHEMA_VERSION),
        kind,
        &mut entries,
    );
    report.matched_bytes = entries.iter().map(|e| u128::from(e.bytes)).sum();
    let target = report.matched_bytes.saturating_sub(u128::from(max_bytes));
    if target == 0 {
        return report;
    }
    entries.sort_unstable_by(|a, b| a.used.cmp(&b.used).then_with(|| a.path.cmp(&b.path)));
    for entry in entries {
        if report.reclaimed_bytes >= target {
            break;
        }
        if Some(entry.path.as_path()) == protected {
            continue;
        }
        if entry.remove_if_idle(root, kind, preview) {
            report.reclaimed_bytes += u128::from(entry.bytes);
            report.entries += 1;
        } else {
            report.skipped += 1;
        }
    }
    report
}

fn directory(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && !schema::linked(&m))
}

// Only a complete publication is expendable. A loose file in an
// intermediate directory must never make the whole subtree eligible.
fn collect_subtree(dir: &Path, kind: &str, entries: &mut Vec<LruEntry>) {
    if !directory(dir) {
        return;
    }
    if schema::is_key(dir) {
        if let Some(entry) = LruEntry::read(dir, kind) {
            entries.push(entry);
        }
        return;
    }
    let Ok(children) = fs::read_dir(dir) else {
        return;
    };
    for child in children.flatten() {
        if child.file_name() != "tmp" && child.file_type().is_ok_and(|ft| ft.is_dir()) {
            collect_subtree(&child.path(), kind, entries);
        }
    }
}

impl LruEntry {
    fn read(dir: &Path, kind: &str) -> Option<Self> {
        let mut artifact = None;
        let mut used = None;
        let mut lock = false;
        let mut bytes = 0_u64;
        for child in fs::read_dir(dir).ok()? {
            let child = child.ok()?;
            let meta = child.metadata().ok()?;
            if !meta.is_file() || schema::linked(&meta) {
                return None;
            }
            match child.file_name().to_str()? {
                ".lock" if meta.len() == 0 => lock = true,
                ".last_used" if meta.len() == 0 => used = Some(meta.modified().ok()?),
                "meta.json" => {}
                _ if meta.len() != 0 && schema::artifact(&child.path(), kind).is_some() => {
                    artifact = Some(child.path())
                }
                _ => return None,
            }
            bytes = bytes.checked_add(meta.len())?;
        }
        if !lock {
            return None;
        }
        Some(Self {
            path: dir.to_owned(),
            artifact: artifact?,
            bytes,
            used: used?,
        })
    }

    fn remove_if_idle(&self, root: &Path, kind: &str, preview: bool) -> bool {
        let Some(namespace) = self.path.parent() else {
            return false;
        };
        if !self.path.starts_with(root)
            || !self
                .path
                .ancestors()
                .take_while(|path| path.starts_with(root))
                .all(directory)
        {
            return false;
        }
        // Never wait for another client while holding our own key.
        let Some(_access) = try_exclusive(&namespace.join(".access")) else {
            return false;
        };
        let Some(_writer) = try_exclusive(&self.path.join(".lock")) else {
            return false;
        };
        let Some(_reader) = try_exclusive(&self.path.join(".last_used")) else {
            return false;
        };
        if Self::read(&self.path, kind).as_ref() != Some(self) {
            return false;
        }
        if preview {
            return true;
        }
        if fs::remove_file(&self.artifact).is_err() {
            return false;
        }
        // Remove individual files. Leave anything added during the scan.
        for name in ["meta.json", ".last_used", ".lock"] {
            let _ = fs::remove_file(self.path.join(name));
        }
        let _ = fs::remove_dir(&self.path);
        true
    }
}

fn try_exclusive(path: &Path) -> Option<fs::File> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || schema::linked(&meta) || meta.len() != 0 {
        return None;
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}
