//! Per-module on-disk cache for typed `Module<Prime>` values.
//!
//! The cache sits after package lowering / resolution and before
//! per-module type checking. A hit deserializes the already typed
//! `Module<Prime>` for one regular module; package-file export block
//! bodies are still checked each run because they are package-boundary
//! forms rather than module bodies.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use blake3::Hasher;

use crate::ast::{Module, Prime};
use crate::cache::identity::{
    COMPILER_CACHE_ID, COMPILER_VERSION, FEATURE_SET, IMPLEMENTATION_TAG,
};
use crate::cache::keys::{PackageModuleKey, PackageName, PipelineTag, TypedModuleDependency};
use crate::path_display::DisplayPath;

pub const CACHE_NAMESPACE: &str = "typed-module";

use crate::unused_code::ModuleWarningFacts;

// Keep compressed cache entries from expanding without a bound. Large
// modules can still use the typed cache without a warning section.
const MAX_WARNING_FACT_BYTES: usize = 16 * 1024 * 1024;

pub(crate) struct TypedModuleEntry {
    pub(crate) module: Module<Prime>,
    pub(crate) warnings: Option<ModuleWarningFacts>,
}

static TEMPFILE_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct TypedModuleCache {
    inner: Backend,
}

#[derive(Debug, Clone)]
enum Backend {
    Active { cache_root: PathBuf, root: PathBuf },
    Disabled,
}

impl TypedModuleCache {
    pub fn open(cache_root: PathBuf) -> std::io::Result<Self> {
        let root = cache_root.join("typed");
        fs::create_dir_all(&root)?;
        write_gitignore_if_absent(&cache_root)?;
        crate::cache::gc::record_cache_open(&cache_root, crate::cache::gc::CacheFamily::Typed);
        Ok(Self {
            inner: Backend::Active { cache_root, root },
        })
    }

    pub fn disabled() -> Self {
        Self {
            inner: Backend::Disabled,
        }
    }

    pub fn is_enabled(&self) -> bool {
        matches!(self.inner, Backend::Active { .. })
    }

    pub fn lookup(&self, key: &TypedModuleCacheKey) -> Option<Module<Prime>> {
        self.lookup_entry(key, false).map(|entry| entry.module)
    }

    pub(crate) fn lookup_entry(
        &self,
        key: &TypedModuleCacheKey,
        with_warnings: bool,
    ) -> Option<TypedModuleEntry> {
        match &self.inner {
            Backend::Disabled => {
                log_probe("miss", key, "cache disabled");
                None
            }
            Backend::Active { cache_root, root } => match read_entry(root, key, with_warnings) {
                Ok(Some(module)) => {
                    crate::cache::gc::record_entry_path_access(
                        cache_root,
                        crate::cache::gc::CacheFamily::Typed,
                        root,
                        &entry_path(root, key),
                    );
                    log_probe("hit", key, "");
                    Some(module)
                }
                Ok(None) => {
                    log_probe("miss", key, "no entry");
                    None
                }
                Err(reason) => {
                    log_probe("miss", key, &reason);
                    None
                }
            },
        }
    }

    pub fn store(&self, key: &TypedModuleCacheKey, module: &Module<Prime>) {
        self.store_entry(key, module, None, true);
    }

    pub(crate) fn store_entry(
        &self,
        key: &TypedModuleCacheKey,
        module: &Module<Prime>,
        warnings: Option<&ModuleWarningFacts>,
        store_typed: bool,
    ) {
        let Backend::Active { cache_root, root } = &self.inner else {
            return;
        };
        if !writes_enabled() {
            return;
        }
        let warning_body = warnings.and_then(encode_warnings);
        if !store_typed && warning_body.is_none() {
            return;
        }
        match write_entry_with_rename(root, key, module, warning_body.as_deref(), |from, to| {
            fs::rename(from, to)
        }) {
            Ok(()) => {
                crate::cache::gc::record_entry_path_access(
                    cache_root,
                    crate::cache::gc::CacheFamily::Typed,
                    root,
                    &entry_path(root, key),
                );
                // Publication is idempotent, but another writer can race this
                // one between lookup and rename. Do not claim which process
                // created the content-addressed entry first.
                log_probe("write", key, "");
            }
            Err(reason) => log_probe("store-fail", key, &reason),
        }
    }
}

#[derive(Debug, Clone)]
pub struct TypedModuleCacheKey {
    // Provenance for probes and the human-readable header only; package
    // configuration is validated before lookup and is not a module-typing
    // input, so this label is deliberately absent from the semantic digest.
    diagnostic_package_name: PackageName,
    module_path: PackageModuleKey,
    pipeline_tag: PipelineTag,
    source_hash: String,
    dep_hash: String,
    hex: String,
}

impl TypedModuleCacheKey {
    pub fn new(
        package_name: PackageName,
        module_path: PackageModuleKey,
        pipeline_tag: PipelineTag,
        source_bytes: &[u8],
        dep_fingerprints: &[TypedModuleDependency],
    ) -> Self {
        let source_hash = blake3::hash(source_bytes).to_hex().to_string();
        let dep_hash = hash_dep_fingerprints(dep_fingerprints);
        let mut h = Hasher::new();
        write_framed(&mut h, CACHE_NAMESPACE.as_bytes());
        write_framed(&mut h, IMPLEMENTATION_TAG.as_bytes());
        write_framed(&mut h, COMPILER_CACHE_ID.as_bytes());
        write_framed(&mut h, pipeline_tag.as_str().as_bytes());
        write_framed(&mut h, module_path.as_str().as_bytes());
        write_framed(&mut h, source_hash.as_bytes());
        write_framed(&mut h, dep_hash.as_bytes());
        Self {
            diagnostic_package_name: package_name,
            module_path,
            pipeline_tag,
            source_hash,
            dep_hash,
            hex: h.finalize().to_hex().to_string(),
        }
    }

    pub fn hex(&self) -> &str {
        &self.hex
    }
}

fn hash_dep_fingerprints(dep_fingerprints: &[TypedModuleDependency]) -> String {
    let mut h = Hasher::new();
    for dep in dep_fingerprints {
        write_framed(&mut h, dep.label().as_bytes());
        write_framed(&mut h, dep.fingerprint().as_str().as_bytes());
    }
    h.finalize().to_hex().to_string()
}

fn read_entry(
    root: &Path,
    key: &TypedModuleCacheKey,
    with_warnings: bool,
) -> Result<Option<TypedModuleEntry>, String> {
    let path = entry_path(root, key);
    let mut file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("open {}: {e}", DisplayPath(&path))),
    };
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| format!("read {}: {e}", DisplayPath(&path)))?;
    let (header_end, header_fields) =
        parse_header(&buf).map_err(|reason| format!("stale {}: {reason}", DisplayPath(&path)))?;
    let body = &buf[header_end..];
    validate_header(&header_fields, key, body)
        .map_err(|reason| format!("stale {}: {reason}", DisplayPath(&path)))?;
    let (typed_body, warning_body) = match header_fields.get("typed_bytes") {
        Some(typed_bytes) => typed_bytes
            .parse::<usize>()
            .ok()
            .and_then(|len| body.split_at_checked(len))
            .ok_or_else(|| format!("stale {}: invalid typed section length", DisplayPath(&path)))?,
        None => (body, &[][..]),
    };
    let module = postcard::from_bytes(typed_body)
        .map_err(|e| format!("stale {}: postcard decode failed: {e}", DisplayPath(&path)))?;
    let warnings = if with_warnings && !warning_body.is_empty() {
        decode_warnings(warning_body)
    } else {
        None
    };
    Ok(Some(TypedModuleEntry { module, warnings }))
}

fn encode_warnings(facts: &ModuleWarningFacts) -> Option<Vec<u8>> {
    if postcard::experimental::serialized_size(facts).ok()? > MAX_WARNING_FACT_BYTES {
        return None;
    }
    let serialized = postcard::to_allocvec(facts).ok()?;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&serialized).ok()?;
    encoder.finish().ok()
}

fn decode_warnings(encoded: &[u8]) -> Option<ModuleWarningFacts> {
    let mut decoder = flate2::bufread::ZlibDecoder::new(encoded);
    let mut serialized = Vec::new();
    (&mut decoder)
        .take((MAX_WARNING_FACT_BYTES + 1) as u64)
        .read_to_end(&mut serialized)
        .ok()?;
    if serialized.len() > MAX_WARNING_FACT_BYTES || !decoder.get_ref().is_empty() {
        return None;
    }
    let (facts, rest) = postcard::take_from_bytes(&serialized).ok()?;
    rest.is_empty().then_some(facts)
}

#[cfg(test)]
fn write_entry(
    root: &Path,
    key: &TypedModuleCacheKey,
    module: &Module<Prime>,
) -> Result<(), String> {
    write_entry_with_rename(root, key, module, None, |from, to| fs::rename(from, to))
}

fn write_entry_with_rename(
    root: &Path,
    key: &TypedModuleCacheKey,
    module: &Module<Prime>,
    warning_body: Option<&[u8]>,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| format!("mkdir {}: {e}", DisplayPath(root)))?;
    let final_path = entry_path(root, key);
    let tmp_path = tempfile_path(root, key);
    let mut body =
        postcard::to_allocvec(module).map_err(|e| format!("postcard encode failed: {e}"))?;
    let typed_bytes = warning_body.map(|warnings| {
        let len = body.len();
        body.extend_from_slice(warnings);
        len
    });
    let header = encode_header(key, &body, typed_bytes);
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("create {}: {e}", DisplayPath(&tmp_path)))?;
        f.write_all(header.as_bytes())
            .map_err(|e| format!("write {}: {e}", DisplayPath(&tmp_path)))?;
        f.write_all(&body)
            .map_err(|e| format!("write {}: {e}", DisplayPath(&tmp_path)))?;
    }
    let existing_destination = || {
        let entry = read_entry(root, key, warning_body.is_some())
            .ok()
            .flatten()?;
        if warning_body.is_some() && entry.warnings.is_none() {
            return Some(Err(
                "existing typed module kept without warning facts".to_owned()
            ));
        }
        Some(Ok(()))
    };
    if let Err(rename_error) = rename(&tmp_path, &final_path) {
        if let Some(result) = existing_destination() {
            let _ = fs::remove_file(&tmp_path);
            return result;
        }
        match fs::remove_file(&final_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(remove_error) => {
                let _ = fs::remove_file(&tmp_path);
                return Err(format!(
                    "rename {} -> {}: {rename_error}; remove invalid destination: {remove_error}",
                    DisplayPath(&tmp_path),
                    DisplayPath(&final_path)
                ));
            }
        }
        if let Err(retry_error) = rename(&tmp_path, &final_path) {
            if let Some(result) = existing_destination() {
                let _ = fs::remove_file(&tmp_path);
                return result;
            }
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "rename {} -> {}: {rename_error}; retry: {retry_error}",
                DisplayPath(&tmp_path),
                DisplayPath(&final_path)
            ));
        }
    }
    Ok(())
}

fn entry_path(root: &Path, key: &TypedModuleCacheKey) -> PathBuf {
    root.join(format!("{}.bin", key.hex()))
}

fn tempfile_path(root: &Path, key: &TypedModuleCacheKey) -> PathBuf {
    let pid = std::process::id();
    let counter = TEMPFILE_COUNTER.fetch_add(1, Ordering::SeqCst);
    root.join(format!("{}.bin.tmp.{pid}-{counter}", key.hex()))
}

fn encode_header(key: &TypedModuleCacheKey, body: &[u8], typed_bytes: Option<usize>) -> String {
    let section = typed_bytes
        .map(|len| format!(" typed_bytes={len}"))
        .unwrap_or_default();
    format!(
        "KIO-TYPED-MODULE-CACHE namespace={namespace} impl={impl_tag} \
         compiler={compiler} features={features} compiler_cache_id={compiler_cache_id} \
         pipeline={pipeline} package={package} module={module} source={source} deps={deps} \
         key={hex} body={body_digest}{section}\n",
        namespace = CACHE_NAMESPACE,
        impl_tag = IMPLEMENTATION_TAG,
        compiler = COMPILER_VERSION,
        features = FEATURE_SET,
        compiler_cache_id = COMPILER_CACHE_ID,
        pipeline = key.pipeline_tag.as_str(),
        package = key.diagnostic_package_name.as_str(),
        module = key.module_path.as_str(),
        source = key.source_hash,
        deps = key.dep_hash,
        hex = key.hex,
        body_digest = blake3::hash(body).to_hex(),
    )
}

fn parse_header(buf: &[u8]) -> Result<(usize, HashMap<String, String>), String> {
    let newline_idx = buf
        .iter()
        .position(|&b| b == b'\n')
        .ok_or_else(|| "missing header newline".to_owned())?;
    let header_bytes = &buf[..newline_idx];
    let header_str =
        std::str::from_utf8(header_bytes).map_err(|_| "header is not valid UTF-8".to_owned())?;
    let rest = header_str
        .strip_prefix("KIO-TYPED-MODULE-CACHE ")
        .ok_or_else(|| format!("missing magic: header `{header_str}`"))?;
    let mut fields = HashMap::new();
    for tok in rest.split(' ') {
        if let Some((k, v)) = tok.split_once('=') {
            fields.insert(k.to_owned(), v.to_owned());
        }
    }
    Ok((newline_idx + 1, fields))
}

fn validate_header(
    fields: &HashMap<String, String>,
    expected: &TypedModuleCacheKey,
    body: &[u8],
) -> Result<(), String> {
    expect_field(fields, "namespace", CACHE_NAMESPACE)?;
    expect_field(fields, "impl", IMPLEMENTATION_TAG)?;
    expect_field(fields, "compiler_cache_id", COMPILER_CACHE_ID)?;
    expect_field(fields, "pipeline", expected.pipeline_tag.as_str())?;
    expect_field(fields, "module", expected.module_path.as_str())?;
    expect_field(fields, "source", &expected.source_hash)?;
    expect_field(fields, "deps", &expected.dep_hash)?;
    expect_field(fields, "key", &expected.hex)?;
    expect_field(fields, "body", blake3::hash(body).to_hex().as_str())?;
    Ok(())
}

fn expect_field(
    fields: &HashMap<String, String>,
    name: &str,
    expected: &str,
) -> Result<(), String> {
    let actual = fields
        .get(name)
        .ok_or_else(|| format!("header missing `{name}=`"))?;
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{name} mismatch: file `{actual}`, expected `{expected}`"
        ))
    }
}

fn write_framed(h: &mut Hasher, bytes: &[u8]) {
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

fn write_gitignore_if_absent(cache_root: &Path) -> std::io::Result<()> {
    fs::create_dir_all(cache_root)?;
    let path = cache_root.join(".gitignore");
    if path.exists() {
        return Ok(());
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(mut f) => f.write_all(b"*\n!.gitignore\n"),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

fn log_probe(kind: &str, key: &TypedModuleCacheKey, reason: &str) {
    let on = std::env::var("KIO_DEBUG_TYPED_CACHE")
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(false);
    if !on {
        return;
    }
    if reason.is_empty() {
        eprintln!(
            "typed-cache: {kind} {} {} {}",
            key.diagnostic_package_name, key.module_path, key.hex
        );
    } else {
        eprintln!(
            "typed-cache: {kind} {} {} {} ({reason})",
            key.diagnostic_package_name, key.module_path, key.hex
        );
    }
}

fn writes_enabled() -> bool {
    std::env::var("KIO_DEBUG_WRITE_TYPED_CACHE")
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> PathBuf {
        let mut p = std::env::temp_dir();
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        p.push(format!(
            "kio-typed-cache-test-{nonce}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[cfg(feature = "surface")]
    #[test]
    fn warning_facts_share_typed_entry_and_optional_decode() {
        let root = tempdir();
        let cache = TypedModuleCache::open(root.clone()).unwrap();
        let key = TypedModuleCacheKey::new(
            PackageName::new("pkg"),
            PackageModuleKey::new("main"),
            PipelineTag::new("probe"),
            b"mod main; fn unused() { () }",
            &[],
        );
        let other_key = TypedModuleCacheKey::new(
            PackageName::new("pkg"),
            PackageModuleKey::new("main"),
            PipelineTag::new("probe"),
            b"mod main; fn different() { () }",
            &[],
        );
        let module = empty_module();
        let source = "mod main; fn unused() { () }";
        let parsed = crate::pass::parser::parse(source).unwrap();
        let facts = crate::unused_code::module_warnings(
            Path::new("main.kio"),
            &parsed,
            source,
            std::iter::empty(),
            crate::unused_code::SourceWarningSelection::ALL,
            || false,
        )
        .unwrap()
        .into_facts(false);
        let serialized = postcard::to_allocvec(&facts).unwrap();
        assert!(!serialized.is_empty());

        cache.store(&key, &module);
        let typed_only = cache.lookup_entry(&key, true).unwrap();
        assert_eq!(typed_only.module, module);
        assert!(typed_only.warnings.is_none());
        let entry_root = root.join("typed");
        let typed_only_bytes = fs::read(entry_path(&entry_root, &key)).unwrap();

        // An optional encode that could not supply bytes leaves a typed hit
        // alone. A non-replacing rename also preserves this valid entry.
        cache.store_entry(&key, &module, None, false);
        assert_eq!(
            fs::read(entry_path(&entry_root, &key)).unwrap(),
            typed_only_bytes
        );
        let encoded = encode_warnings(&facts).unwrap();
        let err = write_entry_with_rename(&entry_root, &key, &module, Some(&encoded), |_, _| {
            Err(std::io::ErrorKind::AlreadyExists.into())
        })
        .unwrap_err();
        assert!(err.contains("existing typed module kept"));
        assert_eq!(
            fs::read(entry_path(&entry_root, &key)).unwrap(),
            typed_only_bytes
        );
        assert!(fs::read_dir(&entry_root).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp.")
        }));

        cache.store_entry(&key, &module, Some(&facts), false);
        let with_facts = cache.lookup_entry(&key, true).unwrap();
        assert_eq!(with_facts.module, module);
        assert_eq!(
            postcard::to_allocvec(&with_facts.warnings.unwrap()).unwrap(),
            serialized
        );
        assert!(cache.lookup_entry(&key, false).unwrap().warnings.is_none());

        fs::copy(
            entry_path(&entry_root, &key),
            entry_path(&entry_root, &other_key),
        )
        .unwrap();
        assert!(cache.lookup_entry(&other_key, true).is_none());
        write_entry_with_rename(&entry_root, &key, &module, Some(b"not zlib"), |from, to| {
            fs::rename(from, to)
        })
        .unwrap();
        let invalid = cache.lookup_entry(&key, true).unwrap();
        assert_eq!(invalid.module, module);
        assert!(invalid.warnings.is_none());

        let _ = fs::remove_dir_all(root);
    }

    fn empty_module() -> Module<Prime> {
        module_named("main")
    }

    fn module_named(name: &str) -> Module<Prime> {
        Module {
            path: crate::ast::ModulePath {
                segments: vec![crate::ast::PathSegment::new(
                    name,
                    crate::span::Span::new(0, 4),
                )],
                span: crate::span::Span::new(0, 4),
            },
            imports: Vec::new(),
            items: Vec::new(),
            meta: crate::ast::Meta::new(crate::span::Span::new(0, 4)),
            doc: None,
        }
    }

    fn assert_no_tempfiles(root: &Path, context: &str) {
        assert!(
            fs::read_dir(root).unwrap().all(|entry| {
                !entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains(".tmp.")
            }),
            "{context} must not leave temporary files behind"
        );
    }

    fn key(source: &[u8], deps: &[TypedModuleDependency]) -> TypedModuleCacheKey {
        key_for_package("pkg", source, deps)
    }

    fn key_for_package(
        package_name: &str,
        source: &[u8],
        deps: &[TypedModuleDependency],
    ) -> TypedModuleCacheKey {
        TypedModuleCacheKey::new(
            PackageName::new(package_name),
            PackageModuleKey::new("main"),
            PipelineTag::new(""),
            source,
            deps,
        )
    }

    #[test]
    fn key_changes_on_source_dependency_and_pipeline_inputs() {
        let base = key(b"mod main;", &[]);
        let source = key(b"mod main; ", &[]);
        let dep = key(
            b"mod main;",
            &[TypedModuleDependency::same_package_module(
                PackageModuleKey::new("dep"),
                crate::cache::keys::SurfaceFingerprint::new("dep"),
            )],
        );
        let pipeline = TypedModuleCacheKey::new(
            PackageName::new("pkg"),
            PackageModuleKey::new("main"),
            PipelineTag::new("another-pipeline."),
            b"mod main;",
            &[],
        );
        assert_ne!(base.hex(), source.hex());
        assert_ne!(base.hex(), dep.hex());
        assert_ne!(base.hex(), pipeline.hex());
        assert_eq!(base.hex().len(), 64);
    }

    #[test]
    fn key_separates_dependency_domains_and_module_identities() {
        let fingerprint = crate::cache::keys::SurfaceFingerprint::new("dep");
        let ordinary = key(
            b"mod main;",
            &[TypedModuleDependency::same_package_module(
                PackageModuleKey::new("dep"),
                fingerprint.clone(),
            )],
        );
        let other_module = key(
            b"mod main;",
            &[TypedModuleDependency::same_package_module(
                PackageModuleKey::new("other-dep"),
                fingerprint.clone(),
            )],
        );
        let macro_def = key(
            b"mod main;",
            &[TypedModuleDependency::same_package_macro_module(
                PackageModuleKey::new("dep"),
                fingerprint,
            )],
        );
        assert_ne!(ordinary.hex(), other_module.hex());
        assert_ne!(ordinary.hex(), macro_def.hex());
    }

    #[test]
    fn disabled_cache_misses_and_ignores_store() {
        let cache = TypedModuleCache::disabled();
        assert!(!cache.is_enabled());
        let key = key(b"mod main;", &[]);
        cache.store(&key, &empty_module());
        assert!(cache.lookup(&key).is_none());
    }

    #[test]
    fn active_cache_roundtrips_module() {
        let dir = tempdir();
        let cache = TypedModuleCache::open(dir.clone()).unwrap();
        let key = key(b"mod main;", &[]);
        assert!(cache.lookup(&key).is_none());
        let module = empty_module();
        cache.store(&key, &module);
        assert_eq!(cache.lookup(&key), Some(module));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cache_observes_entries_published_after_it_opens() {
        let dir = tempdir();
        let early = TypedModuleCache::open(dir.clone()).unwrap();
        let peer = TypedModuleCache::open(dir.clone()).unwrap();
        let key = key(b"mod main;", &[]);
        let module = empty_module();

        peer.store(&key, &module);

        assert_eq!(early.lookup(&key), Some(module));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn concurrent_same_key_publication_is_idempotent() {
        const WRITERS: usize = 2;

        let dir = tempdir();
        let cache = TypedModuleCache::open(dir.clone()).unwrap();
        let root = dir.join("typed");
        let module = empty_module();
        let lookup_key = key_for_package("reader", b"mod main;", &[]);
        assert!(!entry_path(&root, &lookup_key).exists());

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(WRITERS + 1));
        let results = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..WRITERS)
                .map(|writer| {
                    let barrier = barrier.clone();
                    let root = root.clone();
                    scope.spawn(move || {
                        let key = key_for_package(&format!("writer-{writer}"), b"mod main;", &[]);
                        barrier.wait();
                        write_entry(&root, &key, &empty_module())
                    })
                })
                .collect();
            barrier.wait();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect::<Vec<_>>()
        });

        assert!(results.iter().all(Result::is_ok), "{results:?}");
        assert_eq!(cache.lookup(&lookup_key), Some(module));
        assert_no_tempfiles(&root, "same-key publication");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nonreplacing_rename_accepts_a_valid_peer_publication() {
        let dir = tempdir();
        let root = dir.join("typed");
        let key = key(b"mod main;", &[]);
        let module = empty_module();
        write_entry(&root, &key, &module).unwrap();
        let attempts = std::cell::Cell::new(0);

        write_entry_with_rename(&root, &key, &module, None, |_, _| {
            attempts.set(attempts.get() + 1);
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        })
        .unwrap();

        assert_eq!(attempts.get(), 1);
        assert_eq!(
            read_entry(&root, &key, false)
                .unwrap()
                .map(|entry| entry.module),
            Some(module)
        );
        assert_no_tempfiles(&root, "accepting a valid peer entry");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nonreplacing_rename_repairs_a_corrupt_destination() {
        let dir = tempdir();
        let root = dir.join("typed");
        fs::create_dir_all(&root).unwrap();
        let key = key(b"mod main;", &[]);
        let module = empty_module();
        fs::write(entry_path(&root, &key), b"corrupt").unwrap();
        let attempts = std::cell::Cell::new(0);

        write_entry_with_rename(&root, &key, &module, None, |from, to| {
            let attempt = attempts.get();
            attempts.set(attempt + 1);
            if attempt == 0 {
                Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
            } else {
                fs::rename(from, to)
            }
        })
        .unwrap();

        assert_eq!(attempts.get(), 2);
        assert_eq!(
            read_entry(&root, &key, false)
                .unwrap()
                .map(|entry| entry.module),
            Some(module)
        );
        assert_no_tempfiles(&root, "repairing an invalid destination");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_destination_repair_accepts_a_peer_winning_the_retry() {
        let dir = tempdir();
        let root = dir.join("typed");
        fs::create_dir_all(&root).unwrap();
        let key = key(b"mod main;", &[]);
        let module = empty_module();
        fs::write(entry_path(&root, &key), b"corrupt").unwrap();
        let peer_body = postcard::to_allocvec(&module).unwrap();
        let mut peer_entry = encode_header(&key, &peer_body, None).into_bytes();
        peer_entry.extend(peer_body);
        let attempts = std::cell::Cell::new(0);

        write_entry_with_rename(&root, &key, &module, None, |_, to| {
            let attempt = attempts.get();
            attempts.set(attempt + 1);
            if attempt == 1 {
                fs::write(to, &peer_entry).unwrap();
            }
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        })
        .unwrap();

        assert_eq!(attempts.get(), 2);
        assert_eq!(
            read_entry(&root, &key, false)
                .unwrap()
                .map(|entry| entry.module),
            Some(module)
        );
        assert_no_tempfiles(&root, "accepting the peer that won a repair retry");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn semantic_module_identity_reuses_entries_across_package_names() {
        let dir = tempdir();
        let cache = TypedModuleCache::open(dir.clone()).unwrap();
        let package_a = key_for_package("package-a", b"mod main;", &[]);
        let package_b = key_for_package("package-b", b"mod main;", &[]);

        assert_eq!(package_a.hex(), package_b.hex());
        assert_eq!(
            entry_path(Path::new("/cache"), &package_a),
            entry_path(Path::new("/cache"), &package_b)
        );

        let module = empty_module();
        cache.store(&package_a, &module);
        let rel_path = PathBuf::from(format!("{}.bin", package_a.hex()));
        assert!(
            crate::cache::gc::entry_access_secs(
                &dir,
                crate::cache::gc::CacheFamily::Typed,
                &rel_path,
            )
            .is_some()
        );
        crate::cache::gc::remove_entry_access(
            &dir,
            crate::cache::gc::CacheFamily::Typed,
            &rel_path,
        );
        assert_eq!(cache.lookup(&package_b), Some(module));
        assert!(
            crate::cache::gc::entry_access_secs(
                &dir,
                crate::cache::gc::CacheFamily::Typed,
                &rel_path,
            )
            .is_some(),
            "a cross-package hit should refresh the flat semantic entry's access marker"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn typed_entries_are_stored_by_semantic_key() {
        let key = key_for_package("diagnostic-label", b"mod main;", &[]);
        assert_eq!(
            entry_path(Path::new("/cache"), &key),
            Path::new("/cache").join(format!("{}.bin", key.hex()))
        );
    }

    #[test]
    fn module_path_is_carried_by_the_semantic_key() {
        let main = TypedModuleCacheKey::new(
            PackageName::new("pkg"),
            PackageModuleKey::new("pkg/main"),
            PipelineTag::new(""),
            b"mod pkg/main;",
            &[],
        );
        let other = TypedModuleCacheKey::new(
            PackageName::new("pkg"),
            PackageModuleKey::new("pkg/other"),
            PipelineTag::new(""),
            b"mod pkg/main;",
            &[],
        );
        assert_ne!(main.hex(), other.hex());
        assert_ne!(
            entry_path(Path::new("/cache"), &main),
            entry_path(Path::new("/cache"), &other)
        );
    }

    #[test]
    fn stale_header_and_malformed_body_miss() {
        let dir = tempdir();
        let cache = TypedModuleCache::open(dir.clone()).unwrap();
        let old_key = key(b"mod main;", &[]);
        let new_key = key(b"mod main; ", &[]);
        let path = entry_path(&dir.join("typed"), &new_key);
        let body = postcard::to_allocvec(&empty_module()).unwrap();
        let mut stale = encode_header(&old_key, &body, None).into_bytes();
        stale.extend_from_slice(&body);
        fs::write(&path, stale).unwrap();
        assert!(cache.lookup(&new_key).is_none());

        let malformed_body = b"not a postcard module";
        let mut malformed = encode_header(&new_key, malformed_body, None).into_bytes();
        malformed.extend_from_slice(malformed_body);
        fs::write(path, malformed).unwrap();
        assert!(cache.lookup(&new_key).is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn exact_key_header_rejects_a_different_valid_module_body() {
        let dir = tempdir();
        let cache = TypedModuleCache::open(dir.clone()).unwrap();
        let key = key(b"mod main;", &[]);
        let expected_body = postcard::to_allocvec(&empty_module()).unwrap();
        let replacement_body = postcard::to_allocvec(&module_named("test")).unwrap();
        assert_ne!(expected_body, replacement_body);

        let mut swapped = encode_header(&key, &expected_body, None).into_bytes();
        swapped.extend(replacement_body);
        fs::write(entry_path(&dir.join("typed"), &key), swapped).unwrap();

        assert!(cache.lookup(&key).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
