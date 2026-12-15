//! Content-addressed cache for the independent Haskell host executable.
//!
//! A cache miss builds an isolated offline Cabal project containing the
//! generated libraries and the host driver. Its source, manifests, GHC and
//! Cabal identities, and optimization profile all participate in the key.
//! Shared cache code owns locking, atomic publication, and eviction.

use crate::build_cache::{
    ArtifactRequest, BuildCache, CachedArtifact, CompilerAdapter, ProduceCtx, ProduceError,
};
use crate::compiler_admission::{CompilerAdmission, NativeCompileInput};
use crate::compiler_observer::CompilerObserver;
use crate::opt_profile::OptProfile;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod key;

#[cfg(test)]
mod tests;

pub use key::BinInput;

/// Cache-kind segment under the cache root for Haskell artifacts. The
/// shared cache partitions every kind into its own subtree; `"haskell"`
/// is this adapter's.
const HASKELL_CACHE_KIND: &str = "haskell";

/// The published binary's filename inside its `<hex>/` key directory.
const BIN_NAME: &str = "bin";

/// The Haskell adapter's error surface. Carries the shared cache's I/O
/// failures and this adapter's own admission, `ghc`, and spawn failures under
/// one enum. The `produce` closure returns only adapter variants; the
/// shared cache splits the two kinds into [`ProduceError`], which
/// [`unwrap_produce`] folds back.
#[derive(Debug)]
pub enum CacheError {
    /// A cache I/O failure surfaced by the shared machinery (lock,
    /// rename, directory create).
    Io(crate::build_cache::CacheError),
    /// The shared scheduler could not admit the GHC command.
    Admission(crate::compiler_admission::Error),
    /// `ghc --make` exited non-zero (a compile error in the emitted
    /// package or the driver), including its status and captured output.
    GhcFailed { diagnostic: String },
    /// `ghc` or its configured observer could not be spawned.
    GhcSpawn { source: std::io::Error },
}

impl From<crate::build_cache::CacheError> for CacheError {
    fn from(e: crate::build_cache::CacheError) -> Self {
        CacheError::Io(e)
    }
}

impl std::fmt::Display for CacheError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CacheError::Io(e) => write!(f, "{e}"),
            CacheError::Admission(e) => write!(f, "{e}"),
            CacheError::GhcFailed { diagnostic } => write!(f, "Cabal build failed: {diagnostic}"),
            CacheError::GhcSpawn { source } => {
                write!(f, "could not spawn Haskell compiler: {source}")
            }
        }
    }
}

impl std::error::Error for CacheError {}

/// The ghc optimization-level digit for a runner [`OptProfile`]. The
/// `ghc --make` flag is `-O<digit>`. Unlike rust's near-free
/// `opt-level=1`, ghc `-O1` costs real compile time, so `default` stays
/// cheap at `-O0` (coinciding with `unoptimized`); `optimized` is the
/// on-demand thorough `-O2` pass.
fn ghc_opt_level(profile: OptProfile) -> &'static str {
    match profile {
        OptProfile::Unoptimized | OptProfile::Default => "0",
        OptProfile::Optimized => "2",
    }
}

/// The build flags, in the order they're rendered into the key's
/// [`crate::build_cache::InputField::KvPairs`] field and applied to the
/// `ghc --make` invocation. The `-O<level>` optimization level is
/// `--profile`-selected (see [`ghc_opt_level`]); folding it into the key
/// keeps a `-O0` binary from aliasing a `-O2` one. No path-remap flag —
/// GHC has none (see the module docs).
fn build_flags(profile: OptProfile) -> Vec<(String, String)> {
    vec![
        ("workflow".to_owned(), "isolated-cabal-v1".to_owned()),
        ("-O".to_owned(), ghc_opt_level(profile).to_owned()),
    ]
}

/// The cache's public handle. Construct via
/// [`HaskellCache::open`]; `get_or_compile_bin` hangs off
/// `self`. A thin adapter wrapper around the shared [`BuildCache`]; the
/// ghc identity / build flags the adapter keys on are supplied per call
/// through [`BinInput`].
#[derive(Debug, Clone)]
pub struct HaskellCache {
    cache: BuildCache,
    compiler_observer: CompilerObserver,
}

impl HaskellCache {
    /// Open with build-cache policy, compiler observation, and admission.
    pub fn open(
        root: PathBuf,
        compiler_wrapper: Option<OsString>,
        compiler_observer: CompilerObserver,
        max_bytes: Option<u64>,
        compiler_admission: CompilerAdmission,
    ) -> Result<Self, CacheError> {
        let cache = BuildCache::open(root, compiler_wrapper, max_bytes, compiler_admission)?;
        Ok(HaskellCache {
            cache,
            compiler_observer,
        })
    }

    /// Resolve the binary for `tree`. On hit returns the existing binary
    /// path; on miss the shared cache acquires the per-key lock, runs
    /// `ghc --make` into a tempdir, and atomic-renames into place.
    pub fn get_or_compile_bin(
        &self,
        tree: &HaskellBuildTree,
    ) -> Result<CachedArtifact, CacheError> {
        let adapter = BinArtifact {
            tree,
            compiler_observer: &self.compiler_observer,
        };
        self.cache.resolve(&adapter).map_err(unwrap_produce)
    }
}

/// Fold the shared cache's split `ProduceError<CacheError>` back into
/// the adapter's flat [`CacheError`].
fn unwrap_produce(e: ProduceError<CacheError>) -> CacheError {
    match e {
        ProduceError::Compile(c) => c,
        ProduceError::Cache(io) => CacheError::Io(io),
    }
}

/// The complete offline Cabal project, including generated libraries,
/// host driver and manifests. These exact bytes are keyed and materialized.
#[derive(Debug, Clone)]
pub struct HaskellBuildTree {
    pub ghc_identity: String,
    /// Path-sorted `(relative path, bytes)` for source files and manifests.
    pub files: Vec<(PathBuf, Vec<u8>)>,
    /// The `--profile` optimization level, keyed and applied to Cabal.
    pub profile: OptProfile,
}

impl HaskellBuildTree {
    fn bin_input(&self) -> BinInput {
        BinInput {
            ghc_identity: self.ghc_identity.clone(),
            build_flags: build_flags(self.profile),
            build_files: self.files.clone(),
        }
    }
}

/// Build the complete Cabal project on a binary-cache miss.
struct BinArtifact<'a> {
    tree: &'a HaskellBuildTree,
    compiler_observer: &'a CompilerObserver,
}

impl CompilerAdapter for BinArtifact<'_> {
    type Error = CacheError;

    fn request(&self) -> ArtifactRequest {
        let input = self.tree.bin_input();
        ArtifactRequest {
            kind: HASKELL_CACHE_KIND.to_owned(),
            subroot_rel: key::subroot_rel(&self.tree.ghc_identity),
            namespace: "bin".to_owned(),
            role: "bin".to_owned(),
            key_inputs: key::bin_fields(&input),
            hash_domain: None,
            artifact_name: BIN_NAME.to_owned(),
            staged_name: None,
            executable: true,
            meta_json: key::bin_meta_json(&input),
        }
    }

    fn produce(&self, ctx: &ProduceCtx<'_>) -> Result<(), CacheError> {
        let _ignored_cache_wrapper = ctx.compiler_wrapper;
        do_ghc_build(
            self.tree,
            ctx.out_dir,
            self.compiler_observer,
            ctx.compiler_admission,
        )
    }
}

/// Build and stage the host executable in an isolated offline Cabal project.
fn do_ghc_build(
    tree: &HaskellBuildTree,
    out_dir: &Path,
    observer: &CompilerObserver,
    compiler_admission: &CompilerAdmission,
) -> Result<(), CacheError> {
    let build_root = out_dir.join("build");
    write_tree(&build_root, &tree.files)?;
    let cabal_root = out_dir.join("cabal");
    fs::create_dir_all(&cabal_root).map_err(|source| {
        CacheError::Io(crate::build_cache::CacheError::Io {
            path: cabal_root.clone(),
            source,
        })
    })?;
    let config = cabal_root.join("config");
    let config_text = format!(
        "remote-repo-cache: {}\nstore-dir: {}\n",
        cabal_root.join("packages").display(),
        cabal_root.join("store").display()
    );
    fs::write(&config, config_text).map_err(|source| {
        CacheError::Io(crate::build_cache::CacheError::Io {
            path: config.clone(),
            source,
        })
    })?;
    let build_dir = out_dir.join("dist");
    let optimization = match tree.profile {
        OptProfile::Unoptimized | OptProfile::Default => "--disable-optimization",
        OptProfile::Optimized => "--enable-optimization=2",
    };
    let mut cmd = ghc_compile_command(observer);
    cmd.arg(format!("--config-file={}", config.display()))
        .arg("v2-build")
        .arg("exe:kio-runner")
        .arg("--offline")
        .arg("-j1")
        .arg(format!("--builddir={}", build_dir.display()))
        .arg(optimization)
        .env("CABAL_DIR", &cabal_root)
        .env_remove("CABAL_CONFIG")
        .env("GHC_ENVIRONMENT", "-")
        .env_remove("GHC_PACKAGE_PATH")
        .current_dir(&build_root);
    let admitted = compiler_admission
        .acquire_native_for(
            &mut cmd,
            NativeCompileInput::from_lengths(
                tree.files.iter().map(|(_, bytes)| bytes.len() as u64),
            ),
        )
        .map_err(CacheError::Admission)?;
    let out = admitted
        .output()
        .map_err(|source| CacheError::GhcSpawn { source })?;
    if !out.status.success() {
        return Err(CacheError::GhcFailed {
            diagnostic: crate::compiler_failure::describe(&out),
        });
    }
    let mut list = ghc_compile_command(observer);
    list.arg(format!("--config-file={}", config.display()))
        .arg("list-bin")
        .arg("exe:kio-runner")
        .arg("--offline")
        .arg(format!("--builddir={}", build_dir.display()))
        .arg(optimization)
        .env("CABAL_DIR", &cabal_root)
        .env_remove("CABAL_CONFIG")
        .env("GHC_ENVIRONMENT", "-")
        .env_remove("GHC_PACKAGE_PATH")
        .current_dir(&build_root);
    let out = list
        .output()
        .map_err(|source| CacheError::GhcSpawn { source })?;
    if !out.status.success() {
        return Err(CacheError::GhcFailed {
            diagnostic: crate::compiler_failure::describe(&out),
        });
    }
    let bin = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let bin_path = PathBuf::from(bin);
    fs::copy(&bin_path, out_dir.join(BIN_NAME)).map_err(|source| {
        CacheError::Io(crate::build_cache::CacheError::Io {
            path: bin_path,
            source,
        })
    })?;
    Ok(())
}

fn ghc_compile_command(observer: &CompilerObserver) -> Command {
    observer.command(std::ffi::OsStr::new("cabal"), None)
}

/// Write a `(relative path, bytes)` file set under `root`, creating
/// parent directories as needed.
fn write_tree(root: &Path, files: &[(PathBuf, Vec<u8>)]) -> Result<(), CacheError> {
    for (rel, bytes) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                CacheError::Io(crate::build_cache::CacheError::Io {
                    path: parent.to_path_buf(),
                    source: e,
                })
            })?;
        }
        fs::write(&path, bytes).map_err(|e| {
            CacheError::Io(crate::build_cache::CacheError::Io {
                path: path.clone(),
                source: e,
            })
        })?;
    }
    Ok(())
}

/// Probe GHC once and return a stable identity string: the numeric
/// version (`ghc --numeric-version`) plus the `Target platform` field
/// of `ghc --info`. The platform is part of the identity, so the subroot
/// already partitions by host platform without a separate triple
/// segment.
pub fn ghc_identity() -> Result<String, CacheError> {
    let version = Command::new("ghc")
        .arg("--numeric-version")
        .output()
        .map_err(|e| CacheError::GhcSpawn { source: e })?;
    if !version.status.success() {
        return Err(CacheError::GhcFailed {
            diagnostic: crate::compiler_failure::describe(&version),
        });
    }
    let version = String::from_utf8_lossy(&version.stdout).trim().to_owned();

    let info = Command::new("ghc")
        .arg("--info")
        .output()
        .map_err(|e| CacheError::GhcSpawn { source: e })?;
    if !info.status.success() {
        return Err(CacheError::GhcFailed {
            diagnostic: crate::compiler_failure::describe(&info),
        });
    }
    let info = String::from_utf8_lossy(&info.stdout);
    let platform = parse_ghc_target_platform(&info).unwrap_or_default();

    let cabal = Command::new("cabal")
        .arg("--numeric-version")
        .output()
        .map_err(|source| CacheError::GhcSpawn { source })?;
    if !cabal.status.success() {
        return Err(CacheError::GhcFailed {
            diagnostic: crate::compiler_failure::describe(&cabal),
        });
    }
    let cabal = String::from_utf8_lossy(&cabal.stdout);
    Ok(format!("ghc:{version}\n{platform}\ncabal:{}", cabal.trim()))
}

/// Pull the `Target platform` value out of `ghc --info`'s output. The
/// `--info` output is a Haskell-rendered list of `("key","value")`
/// pairs, one per line; this finds the `Target platform` pair and
/// returns its value (e.g. `x86_64-unknown-linux`).
fn parse_ghc_target_platform(info: &str) -> Option<String> {
    for line in info.lines() {
        let line = line.trim().trim_start_matches('[').trim_start_matches(',');
        if let Some(rest) = line.strip_prefix("(\"Target platform\"") {
            // `rest` is like `,"x86_64-unknown-linux")`. Take the text
            // between the next pair of double quotes.
            let after_comma = rest.trim_start_matches(',').trim();
            let inner = after_comma.strip_prefix('"')?;
            let end = inner.find('"')?;
            return Some(inner[..end].to_owned());
        }
    }
    None
}
