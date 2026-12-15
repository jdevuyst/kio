//! Cache layout shared by the runner and its read-only inspector.
//! Pair format changes with the key derivation tag in key.rs.
use std::{fs, path::Path};

pub const CACHE_SCHEMA_VERSION: &str = "v1";

pub fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

pub enum Artifact {
    Library,
    Driver,
}

pub fn artifact(file: &Path, kind: &str) -> Option<Artifact> {
    let key = file.parent()?;
    if !is_key(key) {
        return None;
    }
    let bucket = key.parent()?;
    let schema_root = bucket.ancestors().find(|dir| {
        dir.ends_with(CACHE_SCHEMA_VERSION) && dir.parent().is_some_and(|root| root.ends_with(kind))
    })?;
    if bucket
        .strip_prefix(schema_root)
        .ok()?
        .iter()
        .any(|part| part == "tmp")
    {
        return None;
    }
    match (
        kind,
        bucket.file_name()?.to_str()?,
        file.file_name()?.to_str()?,
    ) {
        ("rlib", "rlibs", "lib.rlib") => Some(Artifact::Library),
        ("rlib", "bins", "bin")
        | ("java", "classes", "classes.jar")
        | ("go" | "haskell" | "swift", "bin", "bin") => Some(Artifact::Driver),
        _ => None,
    }
}

pub fn is_key(dir: &Path) -> bool {
    dir.file_name().and_then(|s| s.to_str()).is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
