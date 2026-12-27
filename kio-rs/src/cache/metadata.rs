//! A marker identifies an entire disposable directory. It describes the
//! layout for cleanup but has no authority over paths or compiler inputs.
use super::gc::CacheFamily;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;

pub(crate) const FILE: &str = ".kio-cache.json";
const FORMAT: &str = "kio-disposable-cache-v1";

/// A directory listing may spell a reserved cache name differently from
/// the compiler. Only native lookup can distinguish an alias from a sibling.
pub(crate) fn listed_as(path: &Path, reserved: &str) -> io::Result<bool> {
    use crate::path_comparison::{EntryComparison, lookup_normalized_entry};
    let Some(name) = path.file_name() else {
        return Ok(false);
    };
    if name == reserved {
        return Ok(true);
    }
    if !name.eq_ignore_ascii_case(reserved) {
        return Ok(false);
    }
    let expected = path.with_file_name(reserved);
    if path.is_symlink() || expected.is_symlink() {
        return Ok(false);
    }
    match lookup_normalized_entry(path, &expected)? {
        EntryComparison::Same => {
            // Two distinct hard links may also have the same native ID.
            // A second listed entry with the exact reserved name wins.
            for entry in fs::read_dir(path.parent().expect("a listed entry has a parent"))? {
                if entry?.file_name() == reserved {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        EntryComparison::Distinct => Ok(false),
        EntryComparison::Undetermined => Err(io::Error::other(format!(
            "cannot identify cache entry {}",
            crate::path_display::DisplayPath(path)
        ))),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Marker {
    format: String,
    pub(crate) description: String,
    layout: String,
}

impl CacheFamily {
    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::PackageCheck => "Package check results",
            Self::Typed => "Typechecked modules",
            Self::EnrichedIr => "Optimized intermediate code",
            Self::Emit => "Emitted source files",
            Self::Artifacts => "Complete target outputs",
            Self::Equiv => "Equivalence checks",
            Self::Doc => "Documentation examples",
        }
    }

    fn layout(self) -> &'static str {
        match self {
            Self::Artifacts => "target-trees-v1",
            _ => "files-v1",
        }
    }
}

impl Marker {
    pub(crate) fn supports(&self, family: CacheFamily) -> bool {
        self.layout == family.layout()
    }

    pub(crate) fn read(dir: &Path) -> io::Result<Option<Self>> {
        let path = dir.join(FILE);
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            res => res?,
        };
        if !meta.is_file() || meta.len() > 4096 {
            return Err(io::Error::other("invalid cache marker"));
        }
        let marker: Self = serde_json::from_slice(&fs::read(path)?)?;
        if marker.format != FORMAT || marker.description.chars().any(char::is_control) {
            return Err(io::Error::other("unrecognized cache marker"));
        }
        Ok(Some(marker))
    }
}

/// Existing directories may contain unrelated work. Leave those unmarked.
/// A reader racing the first marker write can skip caching for that call.
pub(super) fn open(dir: &Path, family: CacheFamily) -> io::Result<()> {
    match fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            if !dir.symlink_metadata()?.is_dir() {
                return Err(io::Error::other("expected a cache directory"));
            }
            if let Some(marker) = Marker::read(dir)? {
                if !marker.supports(family) {
                    return Err(io::Error::other("incompatible cache layout"));
                }
                return Ok(());
            }
            if fs::read_dir(dir)?.next().transpose()?.is_some() {
                return Ok(());
            }
        }
        Err(e) => return Err(e),
    }
    let marker = Marker {
        format: FORMAT.to_owned(),
        description: family.description().to_owned(),
        layout: family.layout().to_owned(),
    };
    let body = serde_json::to_vec(&marker)?;
    match fs::File::create_new(dir.join(FILE)) {
        Ok(mut file) => file.write_all(&body),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            if Marker::read(dir)?.is_some_and(|marker| marker.supports(family)) {
                Ok(())
            } else {
                Err(io::Error::other("cache layout changed during creation"))
            }
        }
        Err(e) => Err(e),
    }
}

/// Before markers existed the directory name was only a hint. Require
/// both the family header and a complete compiler identity for each entry.
pub(crate) fn legacy(path: &Path, family: CacheFamily) -> io::Result<bool> {
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Ok(false);
    }
    let magic = match family {
        CacheFamily::Typed => "KIO-TYPED-MODULE-CACHE",
        CacheFamily::Doc => "KIO-DOC-CACHE",
        CacheFamily::PackageCheck => "KIO-PACKAGE-CHECK-CACHE",
        CacheFamily::Emit => "KIO-EMIT-CACHE",
        CacheFamily::Artifacts => "KIO-ARTIFACT-CACHE",
        CacheFamily::Equiv => "KIO-EQUIV-CACHE",
        CacheFamily::EnrichedIr => "KIO-ENRICHED-CACHE",
    };
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(4096).read_to_end(&mut bytes)?;
    let Some(end) = bytes.iter().position(|&b| b == b'\n') else {
        return Ok(false);
    };
    let Ok(header) = std::str::from_utf8(&bytes[..end]) else {
        return Ok(false);
    };
    Ok(header
        .strip_prefix(magic)
        .is_some_and(|s| s.starts_with(" namespace="))
        && header.split_whitespace().any(|field| {
            field
                .strip_prefix("compiler_cache_id=")
                .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_never_claims_existing_contents() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("typed");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("notes"), b"mine").unwrap();
        open(&dir, CacheFamily::Typed).unwrap();
        assert!(Marker::read(&dir).unwrap().is_none());
        let fresh = tmp.path().join("doc");
        open(&fresh, CacheFamily::Doc).unwrap();
        let mut marker = Marker::read(&fresh).unwrap().unwrap();
        assert!(marker.supports(CacheFamily::Doc));
        marker.layout = "pages-v2".to_owned();
        fs::write(fresh.join(FILE), serde_json::to_vec(&marker).unwrap()).unwrap();
        assert!(open(&fresh, CacheFamily::Doc).is_err());
        assert_eq!(Marker::read(&fresh).unwrap().unwrap().layout, "pages-v2");
    }
}
