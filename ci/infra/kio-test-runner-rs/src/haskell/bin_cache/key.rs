//! Haskell-specific cache inputs: compiler and Cabal identity, profile,
//! and the complete offline project source and manifests.

use crate::build_cache::{InputField, id_segment};
use std::path::PathBuf;

/// Inputs that derive the Haskell binary cache key. Every field
/// participates; dropping or adding one requires a schema bump (the
/// shared [`crate::build_cache::key::SCHEMA_TAG`]).
#[derive(Debug, Clone)]
pub struct BinInput {
    /// GHC version and target platform, plus cabal-install version.
    pub ghc_identity: String,
    /// Sorted, KV-rendered build flags that affect the emitted binary
    /// (the `--profile`-selected `-O<level>` optimization level).
    /// Path-varying flags (`-o`, the `-outputdir`/`-hidir` staging dirs)
    /// are never folded — they're derived per compile and have no
    /// bearing on the output bytes.
    pub build_flags: Vec<(String, String)>,
    /// Sorted source and manifest bytes for the isolated Cabal project.
    pub build_files: Vec<(PathBuf, Vec<u8>)>,
}

/// The binary's ordered key-input field list: `{ghc identity, build
/// flags, build-tree files}`. The shared keyer
/// ([`crate::build_cache::hash_fields`]) folds these into the hex key.
/// A one-level adapter, so no domain separator and no chained sub-key.
pub fn bin_fields(input: &BinInput) -> Vec<InputField> {
    vec![
        InputField::Str(input.ghc_identity.clone()),
        InputField::KvPairs(input.build_flags.clone()),
        InputField::Files(input.build_files.clone()),
    ]
}

/// The toolchain subroot relative path the Haskell adapter partitions
/// the cache by: `ghc-<hex8>`. The `<hex8>` is the first-8 of a BLAKE3
/// hash of the ghc identity (see [`id_segment`]) so a user listing the
/// cache can see which subtree a GHC-toolchain update invalidated.
///
/// The runner builds for the host platform; GHC's target platform is
/// part of the `ghc --info` identity, so the host platform is already
/// baked into the identity and there is no separate triple segment.
pub fn subroot_rel(ghc_identity: &str) -> PathBuf {
    PathBuf::from(format!("ghc-{}", id_segment(ghc_identity)))
}

/// Render the binary `meta.json` sidecar. Readable JSON so a user can
/// `cat` / `jq` it. Hand-rolled to avoid pulling a JSON crate just for
/// this — the sidecar's shape is narrow.
pub fn bin_meta_json(input: &BinInput) -> String {
    let now = unix_now();
    let flags = input
        .build_flags
        .iter()
        .map(|(k, v)| {
            if v.is_empty() {
                json_str(k)
            } else {
                json_str(&format!("{k}={v}"))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "{{\n  \"kind\": \"bin\",\n  \"target\": \"haskell\",\n  \"key\": \"{}\",\n  \
         \"ghc_identity\": {},\n  \"build_flags\": [{}],\n  \"created_at\": {},\n  \
         \"file_count\": {}\n}}\n",
        crate::build_cache::hash_fields(None, &bin_fields(input)),
        json_str(&input.ghc_identity),
        flags,
        now,
        input.build_files.len(),
    )
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Minimal JSON string escaping for the `meta.json` sidecar. The values
/// here (ghc-version strings, flag names) never contain control
/// characters in practice; we still handle quote / backslash /
/// control-byte cases so a hostile value can't break the sidecar.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
