//! Implementation of `kio check`.
//!
//! Walks the current working directory, finds every `*.kio` source
//! file, and routes each to the matching parser entry point: modules
//! and the package's `<name>.pkg.kio` are parsed and checked here. Renders
//! source diagnostics to stderr. On success,
//! exits 0. Timing reports are opt-in.
//!
//! The bulk lives in [`compile_package`], which `kio build` also calls to
//! reach a typed [`Package`] before invoking a backend.
//!
//! Both binaries route through this module: `kio` dispatches via
//! [`crate::pass::full::FullPipeline`] (Surface → Desugared → Lowered →
//! Prime), `kio-prime` via [`crate::prime::pipeline::PrimePipeline`]
//! (Surface → Prime, rejecting surface-only forms in the lowering
//! pass). [`compile_package_with`] is the generic entry point;
//! `prime_only` selects the impl.

// `maybe_par_iter!` / `maybe_into_par_iter!` (`src/par.rs`) leave the
// trailing `.map(…)` to resolve `ParallelIterator` at the call site,
// so the prelude is imported here under `parallel`; with the feature
// off the sequential arm needs no import and rayon is absent.
use super::compilation_warnings::WarningPolicy;
use crate::path_display::{DisplayPath, display_path_from_root};
use crate::unused_code::SourceWarningSelection;
#[cfg(feature = "parallel")]
use rayon::prelude::*;
#[cfg(feature = "lsp")]
use std::collections::HashSet;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use std::collections::BTreeMap;

#[cfg(test)]
mod typed_cache_work_counters {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub(super) struct Counts {
        pub(super) fingerprints: usize,
        pub(super) reachability_roots: usize,
        pub(super) keys: usize,
    }

    thread_local! {
        static COUNTS: Cell<Counts> = const { Cell::new(Counts {
            fingerprints: 0,
            reachability_roots: 0,
            keys: 0,
        }) };
    }

    #[cfg(feature = "surface")]
    pub(super) fn reset() {
        COUNTS.set(Counts::default());
    }

    #[cfg(feature = "surface")]
    pub(super) fn snapshot() -> Counts {
        COUNTS.get()
    }

    pub(super) fn record_fingerprint() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.fingerprints += 1;
            cell.set(counts);
        });
    }

    pub(super) fn record_reachability_root() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.reachability_roots += 1;
            cell.set(counts);
        });
    }

    pub(super) fn record_key() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.keys += 1;
            cell.set(counts);
        });
    }
}

#[cfg(all(test, feature = "surface", feature = "lsp"))]
mod lsp_callable_target_work_counters {
    use std::cell::Cell;

    thread_local! {
        static SCHEMES: Cell<usize> = const { Cell::new(0) };
    }

    pub(super) fn reset() {
        SCHEMES.set(0);
    }

    pub(super) fn record_scheme() {
        SCHEMES.set(SCHEMES.get() + 1);
    }

    pub(super) fn snapshot() -> usize {
        SCHEMES.get()
    }
}

#[cfg(all(test, feature = "surface", feature = "lsp"))]
mod lsp_declaration_site_work_counters {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct Counts {
        pub(super) selective_probes: usize,
        pub(super) declaration_probes: usize,
        pub(super) provider_index_entries: usize,
        pub(super) provider_lookups: usize,
        pub(super) provider_tokenizations: usize,
        pub(super) generated_label_map_builds: usize,
    }

    thread_local! {
        static COUNTS: Cell<Counts> = const { Cell::new(Counts {
            selective_probes: 0,
            declaration_probes: 0,
            provider_index_entries: 0,
            provider_lookups: 0,
            provider_tokenizations: 0,
            generated_label_map_builds: 0,
        }) };
    }

    pub(super) fn reset() {
        COUNTS.set(Counts::default());
    }

    fn update(f: impl FnOnce(&mut Counts)) {
        COUNTS.with(|counts| {
            let mut current = counts.get();
            f(&mut current);
            counts.set(current);
        });
    }

    pub(super) fn record_selective_probe() {
        update(|counts| counts.selective_probes += 1);
    }

    pub(super) fn record_declaration_probe() {
        update(|counts| counts.declaration_probes += 1);
    }

    pub(super) fn record_provider_index_entry() {
        update(|counts| counts.provider_index_entries += 1);
    }

    pub(super) fn record_provider_lookup() {
        update(|counts| counts.provider_lookups += 1);
    }

    pub(super) fn record_provider_tokenization() {
        update(|counts| counts.provider_tokenizations += 1);
    }

    pub(super) fn record_generated_label_map_build() {
        update(|counts| counts.generated_label_map_builds += 1);
    }

    pub(super) fn snapshot() -> Counts {
        COUNTS.get()
    }
}

#[cfg(test)]
mod package_check_cache_work_counters {
    use std::cell::Cell;

    thread_local! {
        static SOURCE_HASHES: Cell<usize> = const { Cell::new(0) };
    }

    #[cfg(feature = "surface")]
    pub(super) fn reset() {
        SOURCE_HASHES.set(0);
    }

    #[cfg(feature = "surface")]
    pub(super) fn snapshot() -> usize {
        SOURCE_HASHES.get()
    }

    pub(super) fn record_source_hash() {
        SOURCE_HASHES.with(|count| count.set(count.get() + 1));
    }
}

use crate::ast::{Module, Prime, Surface};
use crate::cache::keys::{
    DeclaredModulePath, PackageModuleKey, PackageName, PipelineTag, SourceHash, SurfaceFingerprint,
    TypedModuleDependency,
};
use crate::error::Error;
use crate::exit_code::ExitCode;
use crate::package_collection::{self, PackageCollection, PackageEntry, PackageKey, ParsedPackage};
#[cfg(feature = "surface")]
use crate::pass::full::FullPipeline;
use crate::pass::resolve::{LocatedError, ModuleEntry, Package, PackageFileEntry, ResolvePhase};
use crate::pipeline::Pipeline;
#[cfg(feature = "prime")]
use crate::prime::pipeline::PrimePipeline;

mod timings;
use crate::timing::check::{Module as ModuleTiming, Recorder};

const HELP_TEMPLATE: &str =
    "Usage: kio check [--linger[=DURATION]] [--timings[=modules|macros]] [--deny-warnings] [--ignore-warning KEYWORD]... [<module>...]

Typecheck the current package.

Parses the Kio source tree in the current directory, resolves imports
and names, and checks types.

With no positional argument, the whole package is checked. With one or
more <module> selectors, the package is still checked but the selectors
are validated against its module set. A selector is either a module
path (`pkg/utils/string`) or a filename path (`src/utils.kio`).

Without a package file, give all module filenames explicitly. Include
any modules they import. Kio reads only the named files.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, or 90 if
--deny-warnings is set and the check reports warnings. Source errors
return 11–16 and bridge errors return 20. Invalid arguments, unknown
selectors and an empty source tree return 2. I/O and internal errors
return 1.

Options:
  --timings          Show elapsed time, reuse, waits and the slowest work.
  --timings=modules  Show what happened to each module.
  --timings=macros   Show evaluations by macro and call site. Kio′ has no macros.
  --linger[=DURATION]  Keep saved-file analysis in memory. Use 30s, 5m or 1h.
                       See {base}/docs/guides/settings.md.
  --ignore-warning KEYWORD  Hide this warning kind and exclude it from --deny-warnings; repeatable.
  --deny-warnings    Exit with status 90 if a successful check emits warnings.
  -h, --help    Show this help and exit.

See {base}/specs/cli.md#kio-check-module for full command behavior.";

pub fn run(args: &[String], prime_only: bool) -> ExitCode {
    let (policy, args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    if args.iter().any(|a| a == "-h" || a == "--help") {
        crate::help::print(HELP_TEMPLATE, prime_only);
        return ExitCode::Success;
    }
    let (linger, args) = match super::linger::Linger::extract(&args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let (report, args) = match timings::Report::extract(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::Usage;
        }
    };
    let deny_warnings = args.iter().any(|a| a == "--deny-warnings");
    for a in &args {
        if a.starts_with('-') && a != "--deny-warnings" {
            eprintln!("error: unknown flag for `kio check`: {a}");
            return ExitCode::Usage;
        }
    }
    let cwd = match std::env::current_dir().and_then(std::fs::canonicalize) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };
    let outcome = run_check(
        &cwd,
        prime_only,
        policy,
        linger,
        &args,
        deny_warnings,
        report.as_ref().map(|r| &r.recorder),
    );
    if let Some(report) = report {
        report.print(&cwd, prime_only);
    }
    outcome
}

fn run_check(
    cwd: &Path,
    prime_only: bool,
    policy: WarningPolicy,
    linger: Option<super::linger::Linger>,
    args: &[String],
    deny_warnings: bool,
    timings: Option<&Recorder>,
) -> ExitCode {
    let selectors: Vec<crate::cmd::module_selector::Selector> = args
        .iter()
        .filter(|a| a.as_str() != "--deny-warnings")
        .map(|a| crate::cmd::module_selector::parse(a, cwd))
        .collect();
    let inputs = match super::module_selector::inputs(cwd, &selectors) {
        Ok(inputs) => inputs,
        Err(code) => return code,
    };
    // `kio check` only needs the exit code — it discards the typed
    // workspace. `skip_ok = true` lets the orchestrator skip
    // re-typechecking packages whose package-check cache is
    // still valid (see `compile_workspace_with`); we gate that on
    // [`cache::policy::caches_enabled`] so the package-check
    // cache is consulted only when the process didn't opt out via
    // the `--no-cache` CLI flag. With selectors we force `skip_ok =
    // false` so the typed root package is always materialized for
    // selector validation against its module set.
    //
    // We also force `skip_ok = false` when the cwd holds a `*.sig.kio`
    // changelog: the contract-staleness advisory below needs the typed
    // root materialized to compare the live surface against the sealed
    // contract. A package with no sig keeps the cache fast path
    // (open-world: it builds / checks identically).
    let has_sig = inputs.has_signature;
    let skip_ok = selectors.is_empty() && crate::cache::policy::caches_enabled() && !has_sig;
    // Dependencies are materialized at `kio dep fetch`/`update` and committed;
    // analysis walks their re-rooted modules as ordinary source. `check` does
    // not re-materialize.
    let started = timings.filter(|_| linger.is_some()).map(|_| Instant::now());
    let connecting = linger.map(|option| option.start(cwd)).transpose();
    if let (Some(recorder), Some(start)) = (timings, started) {
        recorder.access(|d| d.session = Some(start.elapsed()));
    }
    let mut request = match connecting {
        Ok(request) => request,
        Err(code) => return code,
    };
    if let (Some(recorder), Some(session)) = (timings, &mut request) {
        session.observe(recorder);
    }
    let typed = match super::progress::during_with_detail(
        "Checking package",
        timings.map(|t| move || t.active()),
        || {
            analyze_in_session(
                cwd,
                prime_only,
                skip_ok,
                policy.source_selection(),
                request.as_ref(),
                timings,
                inputs.overlay,
            )
        },
    ) {
        Ok(typed) => typed,
        Err(failure) => return report_analysis_failure(&failure),
    };
    typed.operational_warnings.emit_cache_diagnostics(&policy);
    if !selectors.is_empty() {
        let root = typed
            .root_package
            .as_ref()
            .expect("compile_workspace passes skip_ok = false when selectors are present");
        let available: Vec<(String, PathBuf)> = root
            .modules()
            .map(|(path_str, entry)| (path_str.to_owned(), entry.entry().file_path.clone()))
            .collect();
        if crate::cmd::module_selector::resolve_against_modules(&available, &selectors).is_err() {
            return ExitCode::Usage;
        }
    }

    let signature_warning = selectors.is_empty()
        && typed.root_package.as_ref().is_some_and(|root| {
            let pkg_dir = root
                .package_file()
                .and_then(|f| f.entry().file_path.parent())
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(cwd);
            let advisory = super::sig::unrecorded_breaking_advisory(root.package(), pkg_dir);
            let mut output = String::new();
            let found = super::sig::write_breaking_advisory(advisory, &policy, &mut output);
            eprint!("{output}");
            found
        });

    typed.emit_source_warnings(&policy);
    let mut operational = typed.operational_warnings;
    operational.signature = signature_warning;
    operational.finish(
        &typed.root_key.package_name,
        cwd,
        &typed.warnings,
        deny_warnings,
        &policy,
    )
}

/// Run the full check pipeline (parse → package build → use resolution
/// → cycle check → in-body resolution → type check) over the cwd's
/// source tree. On success returns the typed [`Package`] at the
/// [`Prime`](crate::ast::Prime) phase — macro-position elaborations
/// substituted into the AST and validated as Kio' — ready to feed to a
/// backend; on failure prints the diagnostic to stderr and returns the
/// matching exit code.
///
/// `prime_only` selects which [`Pipeline`] impl drives the lowering
/// and typer halves. When `false`, the kio binary's [`FullPipeline`]
/// runs the full-Kio path through `desugar` + `label_elab` +
/// `typecheck_full`. When `true`, the kio-prime binary's
/// [`PrimePipeline`] runs the Kio'-only path through `prime::lower`
/// + `prime::typer`.
pub fn compile_package(
    prime_only: bool,
) -> Result<crate::prime::typer::ValidatedPrimePackage, ExitCode> {
    // `skip_ok = false`: this entry point's contract is a fully
    // typed root package, so it never skips.
    compile_workspace(prime_only, false).map(|w| {
        w.root_package
            .expect("compile_package passes skip_ok = false, so the root is always typechecked")
    })
}

/// Package-collection-aware compile entry. Returns the typed root
/// [`Package`] alongside any additional packages the collection
/// contains.
///
/// `skip_ok` controls cache-driven typecheck skipping: `kio check`
/// passes `true` (it discards the collection, so a skipped package
/// producing no `Package<Prime>` is harmless); `kio build` passes
/// `false` (it consumes every package's typed form for codegen).
pub fn compile_workspace(
    prime_only: bool,
    skip_ok: bool,
) -> Result<TypedPackageCollection, ExitCode> {
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return Err(ExitCode::Internal);
        }
    };
    compile_workspace_at(&cwd, prime_only, skip_ok)
}

/// As [`compile_workspace`], but takes the workspace root directory
/// as an explicit argument instead of consulting the process's
/// current working directory.
pub fn compile_workspace_at(
    root: &Path,
    prime_only: bool,
    skip_ok: bool,
) -> Result<TypedPackageCollection, ExitCode> {
    analyze_workspace_in_mode(root, prime_only, skip_ok, SourceWarningSelection::ALL)
        .inspect(|typed| {
            typed
                .operational_warnings
                .emit_cache_diagnostics(&WarningPolicy::default())
        })
        .map_err(|fail| report_analysis_failure(&fail))
}

pub(crate) fn analyze_workspace_in_mode(
    root: &Path,
    prime_only: bool,
    skip_ok: bool,
    selection: SourceWarningSelection,
) -> Result<TypedPackageCollection, AnalysisFailure> {
    analyze_in_session(
        root,
        prime_only,
        skip_ok,
        selection,
        None,
        None,
        package_collection::SourceOverlay::empty(),
    )
}

/// Reuse a completed source walk only when the on-disk package-check
/// entry also validates. A parse recorded by the inspector does not by
/// itself establish a successful check. Any miss takes the ordinary path,
/// including its source-order error selection and cache-write warnings.
fn checked_snapshot<P: Pipeline>(
    root: &Path,
    sources: &BTreeMap<PathBuf, String>,
    previous: &str,
    selection: SourceWarningSelection,
) -> Option<TypedPackageCollection>
where
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
{
    let hash = crate::cache::package_check::source_hash(sources);
    if hash.as_str() != previous {
        return None;
    }
    let mut manifests = sources.iter().filter(|(path, _)| {
        path.parent() == Some(root)
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(crate::file_kind::is_package_file)
    });
    let (file, text) = manifests.next()?;
    if manifests.next().is_some() {
        return None;
    }
    let manifest = package_collection::parse_package_manifest(file, text).ok()?;
    let build = manifest.package_file.build.as_ref()?;
    // Symlink destinations and filesystem aliases can change without
    // editing any source file, so revalidate them on every request.
    crate::output_layout::Layout::check(root, build).ok()?;
    let cache_root = crate::cache::roots::configured_root(root, build)?;
    let root_key = PackageKey {
        canonical_dir: root.to_owned(),
        package_name: manifest.package_name,
    };
    let state = PackageCheckCacheState {
        source_hashes: BTreeMap::from([(root_key.clone(), hash)]),
        cache_roots: crate::cache::roots::SemanticCacheRoots::single(root_key.clone(), cache_root),
        cache_tag: PipelineTag::new(P::CACHE_TAG),
    };
    let entry =
        state.load_entry::<P::LoweredPhase>(&state.cache(&root_key), &root_key, selection)?;
    if std::env::var_os("KIO_DEBUG_LINGER").is_some() {
        eprintln!("linger package hit");
    }
    Some(TypedPackageCollection {
        root_key,
        root_package: None,
        warnings: entry.warnings,
        operational_warnings: Default::default(),
    })
}

fn read_saved_sources(root: &Path) -> Option<BTreeMap<PathBuf, String>> {
    package_collection::package_source_paths(root)
        .ok()?
        .into_iter()
        .map(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)))
        .collect()
}

fn analyze_in_session(
    root: &Path,
    prime_only: bool,
    skip_ok: bool,
    selection: SourceWarningSelection,
    request: Option<&super::linger::Request>,
    timings: Option<&Recorder>,
    mut overlay: package_collection::SourceOverlay,
) -> Result<TypedPackageCollection, AnalysisFailure> {
    let discovery = timings.map(|_| Instant::now());
    let caches_enabled = crate::cache::policy::caches_enabled();
    if skip_ok
        && caches_enabled
        && let Some(previous) = request.and_then(|r| r.previous())
        && let Ok(canonical) = root.canonicalize()
        && let Some(sources) = read_saved_sources(&canonical)
    {
        let cached = match prime_only {
            #[cfg(feature = "prime")]
            true => checked_snapshot::<PrimePipeline>(&canonical, &sources, previous, selection),
            #[cfg(feature = "surface")]
            false => checked_snapshot::<FullPipeline>(&canonical, &sources, previous, selection),
            #[cfg(not(all(feature = "surface", feature = "prime")))]
            _ => None,
        };
        if let Some(typed) = cached {
            if let (Some(recorder), Some(start)) = (timings, discovery) {
                recorder.access(|data| {
                    data.discovery = start.elapsed();
                    for path in sources.keys().filter(|p| {
                        p.file_name()
                            .and_then(|f| f.to_str())
                            .is_some_and(crate::file_kind::is_module_file)
                    }) {
                        data.modules.insert(
                            path.clone(),
                            ModuleTiming::Reused {
                                reason: "session + package cache",
                                finished: None,
                            },
                        );
                    }
                });
            }
            return Ok(typed);
        }
        // Reuse this request's reads after an edit. Leave the overlay open
        // so discovery and layout checks still see the actual filesystem.
        for (path, source) in sources {
            overlay.insert(path, source);
        }
    }
    let walk = walk_timed_workspace(root, &overlay, request);
    if let (Some(recorder), Some(start)) = (timings, discovery) {
        recorder.access(|data| data.discovery = start.elapsed());
    }
    let (parsed, elapsed) = walk?;
    match prime_only {
        #[cfg(feature = "prime")]
        true => analyze_parsed_workspace_with::<PrimePipeline>(
            &parsed,
            skip_ok,
            elapsed,
            caches_enabled,
            selection,
            timings,
        ),
        #[cfg(feature = "surface")]
        false => analyze_parsed_workspace_with::<FullPipeline>(
            &parsed,
            skip_ok,
            elapsed,
            caches_enabled,
            selection,
            timings,
        ),
        #[cfg(not(all(feature = "surface", feature = "prime")))]
        _ => panic!("compiler selected a pipeline absent from this build"),
    }
}

/// As [`compile_workspace_at`], but on failure renders the diagnostic
/// into `buf` (with a trailing newline) instead of printing to stderr.
/// Used by the multi-package fan-out so each package's typecheck
/// diagnostics can be buffered and replayed in input order
/// (`cmd::package_fanout`).
pub fn compile_workspace_at_buffered(
    root: &Path,
    prime_only: bool,
    skip_ok: bool,
    buf: &mut String,
) -> Result<TypedPackageCollection, ExitCode> {
    let typed = analyze_workspace_in_mode(root, prime_only, skip_ok, SourceWarningSelection::ALL)
        .map_err(|fail| render_analysis_failure(&fail, buf))?;
    typed
        .operational_warnings
        .write_cache_diagnostics(buf, &WarningPolicy::default());
    Ok(typed)
}

pub(crate) fn compile_prepared_build_buffered(
    inputs: &package_collection::PreparedBuildInputs,
    prime_only: bool,
    selection: SourceWarningSelection,
    buf: &mut String,
) -> Result<TypedPackageCollection, ExitCode> {
    let start = Instant::now();
    let parsed = package_collection::walk_prepared_build(inputs)
        .map_err(|(error, sources)| AnalysisFailure::from_walk_error(error, sources))
        .map_err(|failure| render_analysis_failure(&failure, buf))?;
    let elapsed = start.elapsed();
    let result = match prime_only {
        #[cfg(feature = "prime")]
        true => analyze_parsed_workspace_with::<PrimePipeline>(
            &parsed,
            false,
            elapsed,
            crate::cache::policy::caches_enabled(),
            selection,
            None,
        ),
        #[cfg(feature = "surface")]
        false => analyze_parsed_workspace_with::<FullPipeline>(
            &parsed,
            false,
            elapsed,
            crate::cache::policy::caches_enabled(),
            selection,
            None,
        ),
        #[cfg(not(all(feature = "surface", feature = "prime")))]
        _ => unreachable!("build selected a pipeline absent from this compiler"),
    };
    result.map_err(|failure| render_analysis_failure(&failure, buf))
}

/// In-process variant of [`compile_workspace_at`]: same pipeline,
/// but failures return the structured [`AnalysisFailure`] instead of
/// printing to stderr. Used by [`crate::lsp`] to publish diagnostics
/// over the LSP protocol.
#[cfg(feature = "surface")]
pub fn analyze_workspace_at(
    root: &Path,
    skip_ok: bool,
) -> Result<TypedPackageCollection, AnalysisFailure> {
    analyze_workspace_with_at::<FullPipeline>(
        root,
        skip_ok,
        &package_collection::SourceOverlay::empty(),
    )
}

/// As [`analyze_workspace_at`], but reads each source through
/// `overlay` first ([`package_collection::SourceOverlay::read`]) before
/// falling back to disk. Used by the LSP server to analyze against
/// the editor's authoritative buffer rather than disk for any URI
/// the editor has open.
#[cfg(feature = "surface")]
pub fn analyze_workspace_at_with_overlay(
    root: &Path,
    skip_ok: bool,
    overlay: &package_collection::SourceOverlay,
) -> Result<TypedPackageCollection, AnalysisFailure> {
    analyze_workspace_with_at::<FullPipeline>(root, skip_ok, overlay)
}

/// Run the complete checker on a transient, fully assembled package without
/// reading or replacing the user's semantic cache entries.
#[cfg(feature = "lsp")]
pub(crate) fn check_ephemeral_package(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
) -> Result<(), AnalysisFailure> {
    let parsed = package_collection::walk_with_overlay(root, overlay)
        .map_err(|(error, sources)| AnalysisFailure::from_walk_error(error, sources))?;
    analyze_parsed_workspace_with::<FullPipeline>(
        &parsed,
        false,
        Duration::ZERO,
        false,
        SourceWarningSelection::NONE,
        None,
    )
    .map(drop)
}

/// LSP-specific analysis result produced by
/// [`analyze_workspace_at_with_overlay_lsp`]. Holds the position-keyed
/// type and binder index from the most-recent successful typecheck,
/// plus the file-path → module-path map the LSP handlers need to
/// translate cursor positions into index lookups.
///
/// Only exists when the `full` and `lsp` features are both active —
/// the `PositionIndex` is a `typecheck_full` (full-only) type and
/// hover/goto/references are LSP-only features.
#[cfg(all(feature = "surface", feature = "lsp"))]
#[derive(Debug)]
pub struct LspAnalysis {
    /// The merged position index from the last successful typecheck.
    /// Keyed by `(module_path, Span)` — same semantics as
    /// [`crate::pass::typecheck_full::PositionIndex`].
    pub position_index: crate::pass::typecheck_full::PositionIndex,
    /// Explicit selective aliases have source-local refactoring identities.
    pub(crate) import_aliases: crate::lsp::import_aliases::AliasIndex,
    /// Package source path → slash module-path string.
    /// Built from the lowered workspace's `Package::modules()` entries;
    /// the LSP hover / definition / references handlers use this to
    /// convert a URI into the module path key required by the index.
    pub file_to_module: BTreeMap<PathBuf, String>,
    /// Per-file source text accumulated during the analysis (same map
    /// the diagnostic path builds). The LSP position-conversion layer
    /// uses this to build a [`crate::lsp::positions::LineIndex`] for
    /// files that don't have an open overlay document.
    pub sources: HashMap<PathBuf, String>,
    /// The root package's source-spelled `Lowered` AST. Source-facing LSP
    /// requests format declarations from this tree; synthesized facts live in
    /// the position index.
    pub root_package_lowered: Package<crate::ast::Lowered>,
    /// LSP-only warnings produced from the clean typed snapshot.
    /// These do not participate in the batch compiler's exit-code
    /// contract; the LSP publishes them as `DiagnosticSeverity::WARNING`
    /// after a successful full-package analysis.
    pub warnings: Vec<LspWarning>,
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_import_aliases(
    parsed: &package_collection::ParsedPackageCollection,
    surface_modules: &BTreeMap<PackageKey, Vec<(PathBuf, Module<Surface>)>>,
    sources: &HashMap<PathBuf, String>,
    surface_tokens: &HashMap<PathBuf, Vec<crate::tokens::ClassifiedToken>>,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<crate::lsp::import_aliases::AliasIndex> {
    let mut index = crate::lsp::import_aliases::AliasIndex::default();
    let mut providers = HashSet::new();
    for package in parsed.packages.values() {
        for (path, module) in &package.modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            if let Some(source) = sources.get(path) {
                index.record_literals(module, source);
            }
            if !surface_tokens.contains_key(path) {
                continue;
            }
            for import in &module.imports {
                if let crate::ast::ImportKind::Selective { from, items } = &import.kind
                    && items.iter().any(|item| {
                        matches!(item, crate::ast::ImportItem::Name { alias: Some(_), .. })
                    })
                {
                    providers.insert(from.segments.join("/"));
                }
            }
        }
    }
    if providers.is_empty() && !index.has_literals() {
        return Some(index);
    }
    for (package_key, package) in &parsed.packages {
        let forced_by_file: HashMap<_, _> = surface_modules
            .get(package_key)
            .into_iter()
            .flatten()
            .map(|(path, module)| (path, module))
            .collect();
        for (path, cached_module) in &package.modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            let Some(source) = sources.get(path) else {
                continue;
            };
            let module = forced_by_file.get(path).copied().unwrap_or(cached_module);
            if providers.contains(&cached_module.path.segments.join("/")) {
                index.record_definitions(cached_module, source);
            }
            if surface_tokens.contains_key(path) {
                index.record_module(module, source);
            }
        }
    }
    index.sort_literal_uses();
    Some(index)
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_for_each_surface_labels<'a>(
    module: &'a Module<Surface>,
    mut visit: impl FnMut(&'a crate::ast::Labels<Surface>),
) {
    for item in &module.items {
        match item {
            crate::ast::Item::Labels(labels, _) => visit(labels),
            crate::ast::Item::TypeRecGroup(group) => {
                for member in &group.members {
                    if let crate::ast::TypeRecMember::Labels(labels, _) = member {
                        visit(labels);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_surface_tokens(
    parsed: &package_collection::ParsedPackageCollection,
    surface_modules: &BTreeMap<PackageKey, Vec<(PathBuf, Module<Surface>)>>,
    only_files: Option<&HashSet<PathBuf>>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<HashMap<PathBuf, Vec<crate::tokens::ClassifiedToken>>> {
    let mut sites = HashMap::new();
    let mut by_file = HashMap::new();
    for (package_key, package) in &parsed.packages {
        let forced_by_file: HashMap<_, _> = surface_modules
            .get(package_key)
            .into_iter()
            .flatten()
            .map(|(path, module)| (path.clone(), module))
            .collect();
        for (path, cached_module) in &package.modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            // A focused call can target a provider whose body is not
            // forced. Its parsed header already contains the pattern.
            position_index.record_signature_patterns(path, cached_module);
            if only_files.is_some_and(|files| !files.contains(path)) {
                continue;
            }
            let module = forced_by_file.get(path).copied().unwrap_or(cached_module);
            let source = package
                .sources
                .get(path)
                .expect("every parsed LSP module retains its source");
            let mut names = HashSet::new();
            let tokens = crate::tokens::dump_with_let_sites(source, module, &mut names)
                .expect("a parsed LSP module remains lexically classifiable");
            if let Some(owner) = file_to_module.get(path) {
                sites.insert(owner.as_str(), names);
            }
            by_file.insert(path.clone(), tokens);
        }
    }
    position_index.project_let_hints(&sites);
    Some(by_file)
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_record_rec_group_positions(
    surface_modules: &BTreeMap<PackageKey, Vec<(PathBuf, Module<Surface>)>>,
    lowered: &PackageCollection<crate::ast::Lowered>,
    sources: &HashMap<PathBuf, String>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    use crate::ast::{Item, Type};
    use crate::pass::typecheck_full::ResolvedBinder;

    for (package_key, modules) in surface_modules {
        if cancel_token.is_cancelled() {
            return None;
        }
        let Some(lowered_package) = lowered.packages.get(package_key) else {
            continue;
        };
        for (file_path, module) in modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            let Some(module_path) = file_to_module.get(file_path) else {
                continue;
            };
            let Some(source) = sources.get(file_path) else {
                continue;
            };
            let Some(lowered_module) = lowered_package.package.module(module_path) else {
                continue;
            };
            let Some(members) = position_index.project_recursive_members(
                module_path,
                source,
                module,
                &lowered_module.module,
            ) else {
                continue;
            };
            let member_types: HashMap<&str, Type<crate::ast::Lowered>> = lowered_module
                .module
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::FnDef(def) if members.iter().any(|member| member.name == def.name) => {
                        Some((
                            def.name.as_str(),
                            def.sig.signature_ty(def.ret.clone(), def.meta.span),
                        ))
                    }
                    _ => None,
                })
                .collect();
            let mut record = |name: &str, span, ty: &Type<crate::ast::Lowered>| {
                position_index.record_type(module_path, span, ty.clone());
                position_index.record_binder(
                    module_path,
                    span,
                    ResolvedBinder::Fn {
                        module_path: module_path.clone(),
                        name: name.to_owned(),
                    },
                );
            };
            for member in &members {
                if let Some(ty) = member_types.get(member.name.as_str()) {
                    record(&member.name, member.name_span, ty);
                }
                for (name, span) in &member.calls {
                    if let Some(ty) = member_types.get(name.as_str()) {
                        record(name, *span, ty);
                    }
                }
            }
        }
    }
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_retain_source_written_binders(
    surface_tokens: &HashMap<PathBuf, Vec<crate::tokens::ClassifiedToken>>,
    import_aliases: &crate::lsp::import_aliases::AliasIndex,
    sources: &HashMap<PathBuf, String>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    use crate::pass::typecheck_full::ResolvedBinder;

    let file_by_module: HashMap<_, _> = file_to_module
        .iter()
        .map(|(file_path, module_path)| (module_path.as_str(), file_path))
        .collect();
    let mut declaration_span_remaps = HashMap::new();
    for ((module_path, span), binder) in position_index.declaration_binders_iter() {
        if cancel_token.is_cancelled() {
            return None;
        }
        let name = match binder {
            ResolvedBinder::Local { name, .. } | ResolvedBinder::TypeParam { name, .. } => name,
            _ => continue,
        };
        let Some(file_path) = file_by_module.get(module_path.as_str()) else {
            continue;
        };
        let Some(source) = sources.get(*file_path) else {
            continue;
        };
        if source.get(span.start as usize..span.end as usize) == Some(name) {
            continue;
        }
        let Some(tokens) = surface_tokens.get(*file_path) else {
            continue;
        };
        if let Some(exact) = lsp_named_token_span(
            tokens,
            source,
            *span,
            name,
            crate::tokens::TokenKind::VariableParameter,
        ) {
            declaration_span_remaps.insert((module_path.clone(), *span), exact);
        }
    }
    position_index.remap_local_declaration_spans(&declaration_span_remaps);

    // A placeholder family has one written stem declaration, while its
    // resolved slots have separate hygienic identities. Retain only positions
    // tied to that exact parser-confirmed introduction.
    let placeholder_stems_by_module: HashMap<_, HashMap<_, _>> = file_to_module
        .iter()
        .filter_map(|(file_path, module_path)| {
            let source = sources.get(file_path)?;
            let tokens = surface_tokens.get(file_path)?;
            let stems = tokens
                .iter()
                .filter_map(|token| {
                    let span = token.span;
                    if token.kind != crate::tokens::TokenKind::VariableParameter
                        || span.start == 0
                        || source.as_bytes().get(span.start as usize - 1) != Some(&b'.')
                        || source.as_bytes().get(span.end as usize) != Some(&b'.')
                    {
                        return None;
                    }
                    Some((span, &source[span.start as usize..span.end as usize]))
                })
                .collect();
            Some((module_path.as_str(), stems))
        })
        .collect();

    let source_by_module: HashMap<&str, &str> = file_to_module
        .iter()
        .filter_map(|(file_path, module_path)| {
            sources
                .get(file_path)
                .map(|source| (module_path.as_str(), source.as_str()))
        })
        .collect();
    let retained = position_index.try_retain_binders(|module_path, span, binder| {
        if cancel_token.is_cancelled() {
            return None;
        }
        let Some(source) = source_by_module.get(module_path) else {
            return Some(true);
        };
        if let ResolvedBinder::Local {
            decl_span: Some(declaration),
            ..
        } = binder
            && let Some(stem) = placeholder_stems_by_module
                .get(module_path)
                .and_then(|stems| stems.get(declaration))
        {
            let numbered = source
                .get(span.start as usize..span.end as usize)
                .and_then(|written| written.strip_prefix(*stem))
                .is_some_and(|digits| {
                    !digits.is_empty()
                        && !digits.starts_with('0')
                        && digits.bytes().all(|byte| byte.is_ascii_digit())
                });
            return Some(numbered);
        }
        let written_name = match binder {
            ResolvedBinder::Local { name, .. }
            | ResolvedBinder::TypeParam { name, .. }
            | ResolvedBinder::Fn { name, .. }
            | ResolvedBinder::BlockLabel { name, .. }
            | ResolvedBinder::HostEnvFn { name, .. }
            | ResolvedBinder::Intrinsic { name }
            | ResolvedBinder::TypeAlias { name, .. }
            | ResolvedBinder::HostType { name, .. }
            | ResolvedBinder::Newtype { name, .. } => name,
            ResolvedBinder::NewtypeMember { member, .. }
            | ResolvedBinder::QualifiedImportMember { member, .. } => member,
            ResolvedBinder::QualifiedImport { alias } => alias,
        };
        Some(
            source
                .get(span.start as usize..span.end as usize)
                .is_some_and(|written| {
                    written == written_name
                        || import_aliases.authenticates_binder(module_path, span, written, binder)
                }),
        )
    });
    if !retained {
        return None;
    }
    // The written stem declares a family, not one of its implicit slots.
    // Keep each use's identity and exact goto target, but do not publish the
    // last slot's overwritten declaration type or binder at the shared stem.
    position_index.remove_local_declaration_metadata(
        placeholder_stems_by_module
            .iter()
            .flat_map(|(module_path, stems)| stems.keys().map(move |span| (*module_path, *span))),
    );
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_named_token_span(
    tokens: &[crate::tokens::ClassifiedToken],
    source: &str,
    within: crate::span::Span,
    name: &str,
    kind: crate::tokens::TokenKind,
) -> Option<crate::span::Span> {
    let first = tokens.partition_point(|token| token.span.start < within.start);
    tokens[first..].iter().find_map(|token| {
        if token.span.start >= within.end {
            return None;
        }
        (token.kind == kind
            && token.span.end <= within.end
            && source.get(token.span.start as usize..token.span.end as usize) == Some(name))
        .then_some(token.span)
    })
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_importable_name_binder(
    entry: &crate::pass::resolve::ModuleEntry<crate::ast::Lowered>,
    module_path: &str,
    name: &str,
) -> Option<crate::pass::typecheck_full::ResolvedBinder> {
    use crate::ast::Item;
    use crate::pass::typecheck_full::ResolvedBinder;

    let item_id = entry.scope.lookup(name)?;
    #[cfg(test)]
    lsp_declaration_site_work_counters::record_selective_probe();
    let declaration = crate::pass::resolve::declaration_by_id(&entry.module, item_id)?;
    if let Some(def) = declaration.fn_def().filter(|def| def.name == name) {
        return Some(ResolvedBinder::Fn {
            module_path: module_path.to_owned(),
            name: def.name.clone(),
        });
    }
    if let Some(def) = declaration.type_alias().filter(|def| def.name == name) {
        return Some(ResolvedBinder::TypeAlias {
            module_path: module_path.to_owned(),
            name: def.name.clone(),
        });
    }
    if let Some(def) = declaration.newtype().filter(|def| def.name == name) {
        return Some(ResolvedBinder::Newtype {
            module_path: module_path.to_owned(),
            name: def.name.clone(),
        });
    }
    if let Some(def) = declaration.host_type().filter(|def| def.name == name) {
        return Some(ResolvedBinder::HostType {
            module_path: module_path.to_owned(),
            name: def.name.clone(),
        });
    }
    if let Some(def) = declaration.host_fn().filter(|def| def.name == name) {
        return Some(ResolvedBinder::HostEnvFn {
            module_path: module_path.to_owned(),
            name: def.name.clone(),
        });
    }
    match entry.module.items.get(item_id.item_index())? {
        Item::RecGroup(group, _) => group
            .members
            .iter()
            .find(|def| def.name == name)
            .map(|def| ResolvedBinder::Fn {
                module_path: module_path.to_owned(),
                name: def.name.clone(),
            }),
        Item::FnDef(_)
        | Item::TypeRecGroup(_)
        | Item::Newtype(_)
        | Item::HostFn(_)
        | Item::TypeAlias(_)
        | Item::LiteralAlias(_, _)
        | Item::Labels(_, _)
        | Item::Equiv(_, _)
        | Item::Macro(_, _)
        | Item::Op(_, _)
        | Item::VariadicOperator(_, _)
        | Item::HostType(_) => None,
    }
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_record_surface_declaration_positions(
    parsed: &package_collection::ParsedPackageCollection,
    lowered: &PackageCollection<crate::ast::Lowered>,
    surface_tokens: &HashMap<PathBuf, Vec<crate::tokens::ClassifiedToken>>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    use crate::ast::{ImportItem, ImportKind, Item};
    use crate::pass::typecheck_full::ResolvedBinder;
    use crate::tokens::TokenKind;

    for (package_key, package) in &parsed.packages {
        if cancel_token.is_cancelled() {
            return None;
        }
        let lowered_package = &lowered
            .packages
            .get(package_key)
            .expect("every parsed package has a lowered LSP package")
            .package;
        // A provider map is proportional to modules, while declaration lookup
        // itself uses the resolver-built top-level index. Do not rebuild a
        // provider-wide name map merely because one selective import is open.
        let providers_by_written_path: HashMap<_, _> = package
            .modules
            .iter()
            .filter_map(|(file_path, module)| {
                let semantic_path = file_to_module.get(file_path)?;
                let lowered_module = lowered_package.module(semantic_path)?;
                Some((
                    module_path_key(&module.path),
                    (semantic_path.as_str(), lowered_module),
                ))
            })
            .collect();
        let mut import_binder_cache = HashMap::new();

        for (file_path, module) in &package.modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            let Some(module_path) = file_to_module.get(file_path) else {
                continue;
            };
            let source = package
                .sources
                .get(file_path)
                .expect("every parsed LSP module retains its source");
            let Some(tokens) = surface_tokens.get(file_path) else {
                continue;
            };
            let mut record = |within, name: &str, kind, binder| {
                let span = lsp_named_token_span(tokens, source, within, name, kind)
                    .expect("a surface declaration retains its exact name token");
                position_index.record_binder_declaration(module_path, span, binder);
            };
            for item in &module.items {
                match item {
                    Item::FnDef(def) => record(
                        def.meta.span,
                        &def.name,
                        TokenKind::EntityNameFunction,
                        ResolvedBinder::Fn {
                            module_path: module_path.clone(),
                            name: def.name.clone(),
                        },
                    ),
                    Item::Macro(def, _) => record(
                        def.name_span,
                        &def.name,
                        TokenKind::EntityNameMacro,
                        ResolvedBinder::Fn {
                            module_path: module_path.clone(),
                            name: def.name.clone(),
                        },
                    ),
                    Item::RecGroup(group, _) => {
                        for def in &group.members {
                            record(
                                def.meta.span,
                                &def.name,
                                TokenKind::EntityNameFunction,
                                ResolvedBinder::Fn {
                                    module_path: module_path.clone(),
                                    name: def.name.clone(),
                                },
                            );
                        }
                    }
                    Item::TypeAlias(def) => record(
                        def.meta.span,
                        &def.name,
                        TokenKind::EntityNameType,
                        ResolvedBinder::TypeAlias {
                            module_path: module_path.clone(),
                            name: def.name.clone(),
                        },
                    ),
                    Item::Newtype(def) => {
                        record(
                            def.meta.span,
                            &def.name,
                            TokenKind::EntityNameType,
                            ResolvedBinder::Newtype {
                                module_path: module_path.clone(),
                                name: def.name.clone(),
                            },
                        );
                        for member in [&def.constructor, &def.projector] {
                            record(
                                member.span,
                                &member.name,
                                TokenKind::EntityNameFunction,
                                ResolvedBinder::NewtypeMember {
                                    module_path: module_path.clone(),
                                    newtype: def.name.clone(),
                                    member: member.name.clone(),
                                },
                            );
                        }
                    }
                    Item::TypeRecGroup(group) => {
                        for member in &group.members {
                            match member {
                                crate::ast::TypeRecMember::TypeAlias(def) => record(
                                    def.meta.span,
                                    &def.name,
                                    TokenKind::EntityNameType,
                                    ResolvedBinder::TypeAlias {
                                        module_path: module_path.clone(),
                                        name: def.name.clone(),
                                    },
                                ),
                                crate::ast::TypeRecMember::Newtype(def) => {
                                    record(
                                        def.meta.span,
                                        &def.name,
                                        TokenKind::EntityNameType,
                                        ResolvedBinder::Newtype {
                                            module_path: module_path.clone(),
                                            name: def.name.clone(),
                                        },
                                    );
                                    for member in [&def.constructor, &def.projector] {
                                        record(
                                            member.span,
                                            &member.name,
                                            TokenKind::EntityNameFunction,
                                            ResolvedBinder::NewtypeMember {
                                                module_path: module_path.clone(),
                                                newtype: def.name.clone(),
                                                member: member.name.clone(),
                                            },
                                        );
                                    }
                                }
                                crate::ast::TypeRecMember::Labels(labels, _) => {
                                    if let (Some(name), Some(span)) =
                                        (&labels.type_alias_name, labels.type_alias_span)
                                    {
                                        record(
                                            span,
                                            name,
                                            TokenKind::EntityNameType,
                                            ResolvedBinder::TypeAlias {
                                                module_path: module_path.clone(),
                                                name: name.clone(),
                                            },
                                        );
                                    }
                                }
                            }
                        }
                    }
                    Item::HostFn(def) => record(
                        def.meta.span,
                        &def.name,
                        TokenKind::EntityNameFunction,
                        ResolvedBinder::HostEnvFn {
                            module_path: module_path.clone(),
                            name: def.name.clone(),
                        },
                    ),
                    Item::HostType(def) => record(
                        def.meta.span,
                        &def.name,
                        TokenKind::EntityNameType,
                        ResolvedBinder::HostType {
                            module_path: module_path.clone(),
                            name: def.name.clone(),
                        },
                    ),
                    Item::Labels(labels, _) => {
                        if let (Some(name), Some(span)) =
                            (&labels.type_alias_name, labels.type_alias_span)
                        {
                            record(
                                span,
                                name,
                                TokenKind::EntityNameType,
                                ResolvedBinder::TypeAlias {
                                    module_path: module_path.clone(),
                                    name: name.clone(),
                                },
                            );
                        }
                    }
                    Item::LiteralAlias(_, _)
                    | Item::Equiv(_, _)
                    | Item::Op(_, _)
                    | Item::VariadicOperator(_, _) => {}
                }
            }

            lsp_for_each_surface_labels(module, |labels| {
                for entry in labels.entries.iter() {
                    if cancel_token.is_cancelled() {
                        return;
                    }
                    position_index.record_binder_declaration(
                        module_path,
                        entry.name_span,
                        ResolvedBinder::Newtype {
                            module_path: module_path.clone(),
                            name: entry.name.clone(),
                        },
                    );
                    for (name, member) in [
                        (
                            "mk",
                            entry.members.as_ref().map(|members| &members.constructor),
                        ),
                        (
                            "get",
                            entry.members.as_ref().map(|members| &members.projector),
                        ),
                    ] {
                        let binder = ResolvedBinder::NewtypeMember {
                            module_path: module_path.clone(),
                            newtype: entry.name.clone(),
                            member: name.to_owned(),
                        };
                        if let Some(member) = member {
                            let span = lsp_named_token_span(
                                tokens,
                                source,
                                member.span,
                                name,
                                TokenKind::EntityNameFunction,
                            )
                            .expect("a written nominal member retains its exact role token");
                            position_index.record_binder_declaration(module_path, span, binder);
                        } else {
                            position_index.record_declaration_site_only(
                                module_path,
                                entry.name_span,
                                &binder,
                            );
                        }
                    }
                }
            });
            if cancel_token.is_cancelled() {
                return None;
            }

            for import_ in &module.imports {
                match &import_.kind {
                    ImportKind::Qualified { path, alias } => {
                        let alias_search = crate::span::Span::new(path.span.end, import_.span.end);
                        let alias_span = lsp_named_token_span(
                            tokens,
                            source,
                            alias_search,
                            alias,
                            TokenKind::EntityNameModule,
                        )
                        .expect("a qualified import retains its exact alias token");
                        position_index.record_binder_declaration(
                            module_path,
                            alias_span,
                            ResolvedBinder::QualifiedImport {
                                alias: alias.clone(),
                            },
                        );
                    }
                    ImportKind::Selective { items, from } => {
                        let provider_path = module_path_key(from);
                        let Some((provider_module_path, provider)) =
                            providers_by_written_path.get(&provider_path)
                        else {
                            continue;
                        };
                        for item in items {
                            if cancel_token.is_cancelled() {
                                return None;
                            }
                            let ImportItem::Name {
                                name, span, alias, ..
                            } = item
                            else {
                                continue;
                            };
                            let binder = import_binder_cache
                                .entry((provider_path.clone(), name.clone()))
                                .or_insert_with(|| {
                                    lsp_importable_name_binder(provider, provider_module_path, name)
                                });
                            let Some(binder) = binder.clone() else {
                                continue;
                            };
                            position_index.record_binder(module_path, *span, binder.clone());
                            if let Some(alias) = alias {
                                position_index.record_binder(module_path, alias.span, binder);
                            }
                        }
                    }
                    ImportKind::Intrinsics | ImportKind::Comptime => {}
                }
            }
        }
    }
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_top_level_declaration_query(
    entry: &crate::pass::resolve::ModuleEntry<crate::ast::Lowered>,
    binder: &crate::pass::typecheck_full::ResolvedBinder,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<(crate::span::Span, String, crate::tokens::TokenKind)> {
    use crate::ast::Item;
    use crate::pass::typecheck_full::ResolvedBinder;
    use crate::tokens::TokenKind;

    #[cfg(test)]
    lsp_declaration_site_work_counters::record_declaration_probe();

    match binder {
        ResolvedBinder::Fn { name, .. } => {
            let item_id = entry.scope.lookup(name)?;
            match entry.module.items.get(item_id.0 as usize)? {
                Item::FnDef(def) if def.name == *name => {
                    Some((def.meta.span, name.clone(), TokenKind::EntityNameFunction))
                }
                Item::Macro(def, _) if def.name == *name => {
                    Some((def.name_span, name.clone(), TokenKind::EntityNameMacro))
                }
                Item::RecGroup(group, _) => {
                    let def = group
                        .members
                        .iter()
                        .find(|def| !cancel_token.is_cancelled() && def.name == *name)?;
                    Some((def.meta.span, name.clone(), TokenKind::EntityNameFunction))
                }
                _ => None,
            }
        }
        ResolvedBinder::BlockLabel { .. } => None,
        ResolvedBinder::HostEnvFn { name, .. } => {
            let item_id = entry.scope.lookup(name)?;
            let Item::HostFn(def) = entry.module.items.get(item_id.0 as usize)? else {
                return None;
            };
            (def.name == *name)
                .then(|| (def.meta.span, name.clone(), TokenKind::EntityNameFunction))
        }
        ResolvedBinder::TypeAlias { name, .. } => {
            let item_id = entry.scope.lookup(name)?;
            let def =
                crate::pass::resolve::declaration_by_id(&entry.module, item_id)?.type_alias()?;
            (def.name == *name).then(|| (def.meta.span, name.clone(), TokenKind::EntityNameType))
        }
        ResolvedBinder::HostType { name, .. } => {
            let item_id = entry.scope.lookup(name)?;
            let def =
                crate::pass::resolve::declaration_by_id(&entry.module, item_id)?.host_type()?;
            (def.name == *name).then(|| (def.meta.span, name.clone(), TokenKind::EntityNameType))
        }
        ResolvedBinder::Newtype { name, .. } => {
            let item_id = entry.scope.lookup(name)?;
            let def = crate::pass::resolve::declaration_by_id(&entry.module, item_id)?.newtype()?;
            (def.name == *name).then(|| (def.meta.span, name.clone(), TokenKind::EntityNameType))
        }
        ResolvedBinder::NewtypeMember {
            newtype, member, ..
        } => {
            let item_id = entry.scope.lookup(newtype)?;
            let def = crate::pass::resolve::declaration_by_id(&entry.module, item_id)?.newtype()?;
            let member_def = [&def.constructor, &def.projector]
                .into_iter()
                .find(|candidate| candidate.name == *member)?;
            Some((
                member_def.span,
                member.clone(),
                TokenKind::EntityNameFunction,
            ))
        }
        ResolvedBinder::Local { .. }
        | ResolvedBinder::TypeParam { .. }
        | ResolvedBinder::Intrinsic { .. }
        | ResolvedBinder::QualifiedImport { .. }
        | ResolvedBinder::QualifiedImportMember { .. } => None,
    }
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_generated_label_newtype(
    binder: &crate::pass::typecheck_full::ResolvedBinder,
) -> Option<&str> {
    match binder {
        crate::pass::typecheck_full::ResolvedBinder::Newtype { name, .. } => Some(name),
        crate::pass::typecheck_full::ResolvedBinder::NewtypeMember { newtype, .. } => Some(newtype),
        _ => None,
    }
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_generated_label_declaration_spans(
    module: &Module<Surface>,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<HashMap<String, crate::span::Span>> {
    #[cfg(test)]
    lsp_declaration_site_work_counters::record_generated_label_map_build();
    let mut declarations = HashMap::new();
    lsp_for_each_surface_labels(module, |labels| {
        for entry in &labels.entries {
            if cancel_token.is_cancelled() {
                return;
            }
            declarations.insert(entry.name.clone(), entry.name_span);
        }
    });
    if cancel_token.is_cancelled() {
        return None;
    }
    Some(declarations)
}

/// Focused analysis deliberately indexes occurrences only in the selected
/// shard. Definition still needs exact remote targets, so resolve the distinct
/// missing semantic identities through the provider's existing scope and
/// tokenize each referenced provider at most once. Provider positions are
/// retained only in the declaration-site map, never in the occurrence index.
#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_record_missing_declaration_sites(
    parsed: &package_collection::ParsedPackageCollection,
    lowered: &PackageCollection<crate::ast::Lowered>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    let missing =
        position_index.try_missing_declaration_site_binders(|| cancel_token.is_cancelled())?;
    if missing.is_empty() {
        return Some(());
    }
    let mut provider_tokens = HashMap::new();
    let mut provider_label_declarations = HashMap::new();
    let mut providers = HashMap::new();

    // Build the cross-package owner index once. A focused shard can mention
    // many remote declarations, so searching every package and its surface
    // module vector independently for each binder would make this K * M in
    // the number of missing targets and workspace modules.
    for (package_key, lowered_package) in &lowered.packages {
        if cancel_token.is_cancelled() {
            return None;
        }
        let parsed_package = parsed.packages.get(package_key)?;
        let surface_by_file: HashMap<_, _> = parsed_package
            .modules
            .iter()
            .map(|(file_path, module)| (file_path.as_path(), module))
            .collect();
        for (owner, lowered_entry) in lowered_package.package.modules() {
            if cancel_token.is_cancelled() {
                return None;
            }
            #[cfg(test)]
            lsp_declaration_site_work_counters::record_provider_index_entry();
            let file_path = &lowered_entry.file_path;
            let Some(surface_module) = surface_by_file.get(file_path.as_path()).copied() else {
                continue;
            };
            let Some(source) = parsed_package.sources.get(file_path) else {
                continue;
            };
            providers
                .entry(owner)
                .or_insert((lowered_entry, file_path, surface_module, source));
        }
    }

    for binder in missing {
        if cancel_token.is_cancelled() {
            return None;
        }
        let owner = match &binder {
            crate::pass::typecheck_full::ResolvedBinder::Fn { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::BlockLabel { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::HostEnvFn { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::TypeAlias { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::HostType { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::Newtype { module_path, .. }
            | crate::pass::typecheck_full::ResolvedBinder::NewtypeMember { module_path, .. } => {
                module_path
            }
            crate::pass::typecheck_full::ResolvedBinder::Local { .. }
            | crate::pass::typecheck_full::ResolvedBinder::TypeParam { .. }
            | crate::pass::typecheck_full::ResolvedBinder::Intrinsic { .. }
            | crate::pass::typecheck_full::ResolvedBinder::QualifiedImport { .. }
            | crate::pass::typecheck_full::ResolvedBinder::QualifiedImportMember { .. } => {
                continue;
            }
        };

        #[cfg(test)]
        lsp_declaration_site_work_counters::record_provider_lookup();
        let Some(&(lowered_entry, file_path, surface_module, source)) =
            providers.get(owner.as_str())
        else {
            continue;
        };
        let Some((within, name, kind)) =
            lsp_top_level_declaration_query(lowered_entry, &binder, cancel_token)
        else {
            continue;
        };
        if cancel_token.is_cancelled() {
            return None;
        }

        if !provider_tokens.contains_key(file_path) {
            #[cfg(test)]
            lsp_declaration_site_work_counters::record_provider_tokenization();
            let tokens = crate::tokens::dump_with_module(source, surface_module)
                .expect("a parsed provider module remains lexically classifiable");
            provider_tokens.insert(file_path.clone(), tokens);
        }
        let tokens = provider_tokens
            .get(file_path)
            .expect("inserted provider tokens before lookup");
        let mut span = lsp_named_token_span(tokens, source, within, &name, kind);
        if span.is_none() {
            let Some(newtype) = lsp_generated_label_newtype(&binder) else {
                continue;
            };
            if !provider_label_declarations.contains_key(file_path) {
                let declarations =
                    lsp_generated_label_declaration_spans(surface_module, cancel_token)?;
                provider_label_declarations.insert(file_path.clone(), declarations);
            }
            span = provider_label_declarations
                .get(file_path)
                .and_then(|declarations| declarations.get(newtype))
                .copied();
        }
        if let Some(span) = span {
            position_index.record_declaration_site_only(owner, span, &binder);
        }
    }
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_record_block_positions(
    surface_modules: &BTreeMap<PackageKey, Vec<(PathBuf, Module<Surface>)>>,
    declarations: &BTreeMap<PackageKey, crate::pass::full::LspSourceDeclarations>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    for (package_key, modules) in surface_modules {
        let facts = declarations.get(package_key)?;
        let mut by_module: BTreeMap<&str, BTreeMap<&str, _>> = BTreeMap::new();
        for fact in &facts.blocks {
            if cancel_token.is_cancelled() {
                return None;
            }
            by_module
                .entry(&fact.source_module)
                .or_default()
                .insert(&fact.source_name, fact);
        }
        for (file, module) in modules {
            let declared_path = module.path.segments.join("/");
            let Some(selected) = by_module.get(declared_path.as_str()) else {
                continue;
            };
            crate::lsp::block_labels::record_module(
                module,
                file_to_module.get(file)?,
                selected,
                file_to_module,
                position_index,
                || cancel_token.is_cancelled(),
            )?;
        }
    }
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_reconcile_call_presentations(
    surface_modules: &BTreeMap<PackageKey, Vec<(PathBuf, Module<Surface>)>>,
    file_to_module: &BTreeMap<PathBuf, String>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    for modules in surface_modules.values() {
        for (file, module) in modules {
            if cancel_token.is_cancelled() {
                return None;
            }
            position_index.reconcile_call_presentations(file_to_module.get(file)?, || {
                crate::lsp::signature_help::written_call_arguments(module)
            });
        }
    }
    Some(())
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_record_callable_declaration_positions(
    _parsed: &package_collection::ParsedPackageCollection,
    callable_declarations: &BTreeMap<PackageKey, crate::pass::full::LspSourceDeclarations>,
    lowered: &PackageCollection<crate::ast::Lowered>,
    position_index: &mut crate::pass::typecheck_full::PositionIndex,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<()> {
    use crate::ast::{Item, Lowered};
    use crate::pass::op_fold::{
        ResolvedBuiltinKind, ResolvedCallableTarget, ResolvedCallableTypeHead,
    };
    use crate::pass::typecheck_core::{
        InternedType, comptime_scheme, intrinsic_scheme, newtype_member_scheme_in_module,
        nominal_segments_in_module, synth_env_fn_def_in_module, synth_top_fn_def_in_module,
    };
    use crate::pass::typecheck_full::ResolvedBinder;

    #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
    enum ModuleCallableKey {
        Function {
            owner: String,
            name: String,
        },
        NewtypeMember {
            owner: String,
            newtype: String,
            member: String,
        },
    }

    for (package_key, facts) in callable_declarations {
        if cancel_token.is_cancelled() {
            return None;
        }
        let facts = &facts.callables;
        if facts.is_empty() {
            continue;
        }
        let lowered_package = &lowered
            .packages
            .get(package_key)
            .expect("every parsed package has a lowered LSP package")
            .package;
        let needed_module_targets = facts
            .iter()
            .filter_map(|fact| {
                let ResolvedCallableTarget::Module { owner, member, .. } = &fact.target else {
                    return None;
                };
                let owner = module_path_key(owner);
                match member.as_slice() {
                    [name] => Some(ModuleCallableKey::Function {
                        owner,
                        name: name.clone(),
                    }),
                    [newtype, member] => Some(ModuleCallableKey::NewtypeMember {
                        owner,
                        newtype: newtype.clone(),
                        member: member.clone(),
                    }),
                    [] | [_, _, ..] => {
                        unreachable!("callable resolver admits only function/member targets")
                    }
                }
            })
            .collect::<BTreeSet<_>>();
        let mut module_targets: HashMap<
            ModuleCallableKey,
            (ResolvedBinder, InternedType<Lowered>),
        > = HashMap::new();
        for key in &needed_module_targets {
            if cancel_token.is_cancelled() {
                return None;
            }
            #[cfg(test)]
            lsp_callable_target_work_counters::record_scheme();
            let (owner, name) = match key {
                ModuleCallableKey::Function { owner, name } => (owner, name),
                ModuleCallableKey::NewtypeMember { owner, newtype, .. } => (owner, newtype),
            };
            let entry = lowered_package
                .module(owner)
                .expect("resolved callable owner remains in the lowered package");
            let item_id = entry
                .scope
                .lookup(name)
                .expect("resolved callable remains in its owner scope");
            let item = entry
                .module
                .items
                .get(item_id.item_index())
                .expect("owner scope points at a top-level item");
            let (binder, ty) = match key {
                ModuleCallableKey::NewtypeMember {
                    newtype, member, ..
                } => {
                    let def = crate::pass::resolve::declaration_by_id(&entry.module, item_id)
                        .and_then(crate::pass::resolve::TopLevelDeclaration::newtype)
                        .expect("resolved callable newtype remains in its owner scope");
                    let nominal_segments =
                        nominal_segments_in_module(owner, newtype, def.meta.span);
                    let ty = newtype_member_scheme_in_module(
                        def,
                        member,
                        &nominal_segments,
                        &entry.module,
                        Some(lowered_package),
                        def.meta.span,
                    )
                    .expect("resolved callable newtype member retains its scheme")
                    .ty;
                    (
                        ResolvedBinder::NewtypeMember {
                            module_path: owner.clone(),
                            newtype: newtype.clone(),
                            member: member.clone(),
                        },
                        ty,
                    )
                }
                ModuleCallableKey::Function { name, .. } => match item {
                    Item::Macro(def, _) => (
                        ResolvedBinder::Fn {
                            module_path: owner.clone(),
                            name: name.clone(),
                        },
                        InternedType::fresh(crate::pass::resolve::qualify_contract_type_in_module(
                            &def.call_ty,
                            &entry.module,
                            &HashMap::new(),
                        )),
                    ),
                    Item::FnDef(def) => (
                        ResolvedBinder::Fn {
                            module_path: owner.clone(),
                            name: name.clone(),
                        },
                        synth_top_fn_def_in_module(
                            def,
                            &entry.module,
                            Some(lowered_package),
                            def.meta.span,
                        )
                        .ty,
                    ),
                    Item::RecGroup(_, ext) => match *ext {},
                    Item::HostFn(host) => (
                        ResolvedBinder::HostEnvFn {
                            module_path: owner.clone(),
                            name: name.clone(),
                        },
                        synth_env_fn_def_in_module(
                            host,
                            &entry.module,
                            Some(lowered_package),
                            host.meta.span,
                        )
                        .ty,
                    ),
                    _ => unreachable!("owner scope and callable resolver agree on item kind"),
                },
            };
            module_targets.insert(key.clone(), (binder, ty));
        }

        for fact in facts {
            if cancel_token.is_cancelled() {
                return None;
            }
            let source_segments = fact.source_path.segments();
            let leaf = source_segments
                .last()
                .expect("a lexical callable path is non-empty");
            match &fact.target {
                ResolvedCallableTarget::Builtin { kind, name } => {
                    debug_assert_eq!(source_segments.len(), 1);
                    let synth = match kind {
                        ResolvedBuiltinKind::Intrinsic => {
                            intrinsic_scheme::<Lowered>(name, leaf.span).and_then(Result::ok)
                        }
                        ResolvedBuiltinKind::Comptime => {
                            crate::comptime::ComptimeBuiltin::from_public_name(name).and_then(
                                |builtin| {
                                    comptime_scheme::<Lowered>(builtin, leaf.span)
                                        .ok()
                                        .flatten()
                                },
                            )
                        }
                    };
                    if let Some(synth) = synth {
                        position_index.record_type_with_identity(
                            &fact.source_module,
                            leaf.span,
                            synth.ty,
                            HashSet::new(),
                        );
                    }
                    if matches!(kind, ResolvedBuiltinKind::Intrinsic) {
                        position_index.record_binder(
                            &fact.source_module,
                            leaf.span,
                            ResolvedBinder::Intrinsic { name: name.clone() },
                        );
                    }
                }
                ResolvedCallableTarget::Module {
                    owner,
                    member,
                    source_type,
                    ..
                } => {
                    let owner_path = module_path_key(owner);

                    if source_segments.len() == member.len() + 1 {
                        let alias = &source_segments[0];
                        position_index.record_binder(
                            &fact.source_module,
                            alias.span,
                            ResolvedBinder::QualifiedImport {
                                alias: alias.name.clone(),
                            },
                        );
                    }

                    match member.as_slice() {
                        [name] => {
                            debug_assert!(matches!(source_segments.len(), 1 | 2));
                            let key = ModuleCallableKey::Function {
                                owner: owner_path,
                                name: name.clone(),
                            };
                            let (binder, ty) = module_targets
                                .get(&key)
                                .expect("resolved callable function remains in its owner module");
                            position_index.record_binder(
                                &fact.source_module,
                                leaf.span,
                                binder.clone(),
                            );
                            position_index.record_type_with_identity(
                                &fact.source_module,
                                leaf.span,
                                ty.clone(),
                                HashSet::new(),
                            );
                        }
                        [type_name, member_name] => {
                            debug_assert!(matches!(source_segments.len(), 2 | 3));
                            let type_segment = &source_segments[source_segments.len() - 2];
                            let source_type = source_type
                                .as_ref()
                                .expect("a resolved newtype member retains its source head");
                            let source_binder = match source_type {
                                ResolvedCallableTypeHead::TypeAlias { owner, name } => {
                                    ResolvedBinder::TypeAlias {
                                        module_path: module_path_key(owner),
                                        name: name.clone(),
                                    }
                                }
                                ResolvedCallableTypeHead::Newtype { owner, name } => {
                                    ResolvedBinder::Newtype {
                                        module_path: module_path_key(owner),
                                        name: name.clone(),
                                    }
                                }
                            };
                            position_index.record_binder(
                                &fact.source_module,
                                type_segment.span,
                                source_binder,
                            );
                            position_index.record_binder(
                                &fact.source_module,
                                leaf.span,
                                ResolvedBinder::NewtypeMember {
                                    module_path: owner_path.clone(),
                                    newtype: type_name.clone(),
                                    member: member_name.clone(),
                                },
                            );
                            let key = ModuleCallableKey::NewtypeMember {
                                owner: owner_path,
                                newtype: type_name.clone(),
                                member: member_name.clone(),
                            };
                            let (_, ty) = module_targets
                                .get(&key)
                                .expect("resolved callable newtype remains in its owner module");
                            position_index.record_type_with_identity(
                                &fact.source_module,
                                leaf.span,
                                ty.clone(),
                                HashSet::new(),
                            );
                        }
                        [] | [_, _, ..] => {
                            unreachable!("callable resolver admits only function/member targets")
                        }
                    }
                }
            }
        }
    }
    Some(())
}

#[cfg(feature = "lsp")]
pub use crate::unused_code::{SourceWarning as LspWarning, SourceWarningKind as LspWarningKind};

#[cfg(all(feature = "surface", feature = "lsp"))]
#[derive(Clone, Default)]
pub(crate) struct LspUserMacroMemos {
    revisions: crate::pass::typecheck_core::PackageTypecheckRevisionStore<
        PackageKey,
        SourceHash,
        crate::ast::Lowered,
    >,
    collect_refactoring_facts: bool,
}

#[cfg(all(feature = "surface", feature = "lsp"))]
impl LspUserMacroMemos {
    pub(crate) fn for_editor() -> Self {
        Self {
            collect_refactoring_facts: true,
            ..Self::default()
        }
    }

    fn position_index(&self) -> crate::pass::typecheck_full::PositionIndex {
        if self.collect_refactoring_facts {
            crate::pass::typecheck_full::PositionIndex::for_refactoring()
        } else {
            crate::pass::typecheck_full::PositionIndex::new()
        }
    }

    fn scope_for(
        &self,
        package_key: &PackageKey,
        package_fingerprint: &SourceHash,
        package: &crate::pass::alpha_normalize::AlphaNormalizedPackage<crate::ast::Lowered>,
    ) -> std::sync::Arc<crate::pass::typecheck_core::PackageTypecheckScope<crate::ast::Lowered>>
    {
        let scope = self
            .revisions
            .scope_for_normalized(package_key, package_fingerprint, package);
        if self.collect_refactoring_facts {
            scope.with_refactoring_facts()
        } else {
            scope
        }
    }
}

/// LSP-specific variant of [`analyze_workspace_at_with_overlay`].
/// Runs the full pipeline and, on success, captures the
/// [`crate::pass::typecheck_full::PositionIndex`] and file-to-module map in
/// an [`LspAnalysis`]. On failure returns the normal
/// [`AnalysisFailure`].
///
/// The standard analysis path consumes the checked Lowered package into
/// Prime. This variant retains the checked position index for editor queries
/// while formatting declarations from the original source-spelled tree.
#[cfg(all(feature = "surface", feature = "lsp"))]
pub fn analyze_workspace_at_with_overlay_lsp(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
) -> Result<LspAnalysis, AnalysisFailure> {
    let cancel_token = crate::lsp::cancel::CancellationToken::new();
    analyze_workspace_at_with_overlay_lsp_cancellable(root, overlay, &cancel_token)
        .expect("uncancelled LSP analysis cannot be cancelled")
}

#[cfg(all(feature = "surface", feature = "lsp"))]
pub(crate) fn analyze_workspace_at_with_overlay_lsp_cancellable(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    let memos = LspUserMacroMemos::default();
    analyze_workspace_at_with_overlay_lsp_cancellable_with_memos(
        root,
        overlay,
        cancel_token,
        &memos,
    )
}

#[cfg(all(feature = "surface", feature = "lsp"))]
pub(crate) fn analyze_workspace_at_with_overlay_lsp_cancellable_with_memos(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    cancel_token: &crate::lsp::cancel::CancellationToken,
    user_macro_memos: &LspUserMacroMemos,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    analyze_workspace_at_with_overlay_lsp_with_declarations(
        root,
        overlay,
        cancel_token,
        user_macro_memos,
        &mut None,
    )
}

/// Retain the already-discovered declaration identities independently of a
/// later body/typing failure. This adds no source walk or parser pass.
#[cfg(all(feature = "surface", feature = "lsp"))]
pub(crate) fn analyze_workspace_at_with_overlay_lsp_with_declarations(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    cancel_token: &crate::lsp::cancel::CancellationToken,
    user_macro_memos: &LspUserMacroMemos,
    declarations: &mut Option<BTreeMap<PathBuf, String>>,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    if cancel_token.is_cancelled() {
        return None;
    }
    let parsed_ws = match package_collection::walk_with_overlay(root, overlay) {
        Ok(parsed) => parsed,
        Err((error, sources)) => {
            return Some(Err(AnalysisFailure::from_walk_error(error, sources)));
        }
    };
    if cancel_token.is_cancelled() {
        return None;
    }
    *declarations = Some(
        parsed_ws
            .packages
            .values()
            .flat_map(|package| {
                package.modules.iter().filter_map(|(path, module)| {
                    let name = module_path_key(&module.path);
                    // Discovery precedes Package::build's path validation.
                    // A provider edge is usable only under its owning root.
                    let layout = crate::file_kind::ModuleLayout::from_manifest(
                        package.package_file.is_some(),
                    );
                    let relative = path.strip_prefix(&package.root_dir).ok()?;
                    (layout.module_path(relative)? == Path::new(&format!("{name}.kio")))
                        .then(|| (path.clone(), name))
                })
            })
            .collect(),
    );
    analyze_inspector(parsed_ws, cancel_token, user_macro_memos, None)
}

#[cfg(feature = "lsp")]
pub(crate) fn analyze_saved_session(
    parsed_ws: package_collection::ParsedPackageCollection,
    memos: &LspUserMacroMemos,
) -> Result<LspAnalysis, AnalysisFailure> {
    analyze_inspector(
        parsed_ws,
        &crate::lsp::cancel::CancellationToken::new(),
        memos,
        None,
    )
    .expect("a saved-file request has no cancellation source")
}

#[cfg(feature = "repl-core")]
pub(crate) fn analyze_prompt(
    parsed: package_collection::ParsedPackageCollection,
    file: &Path,
) -> Result<LspAnalysis, AnalysisFailure> {
    analyze_inspector(
        parsed,
        &crate::lsp::cancel::CancellationToken::new(),
        &LspUserMacroMemos::default(),
        Some(file),
    )
    .expect("a prompt has no cancellation source")
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn analyze_inspector(
    parsed_ws: package_collection::ParsedPackageCollection,
    cancel_token: &crate::lsp::cancel::CancellationToken,
    user_macro_memos: &LspUserMacroMemos,
    prompt: Option<&Path>,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    use crate::ast::Lowered;
    use crate::pass::typecheck_full::check_normalized_package_collect_errors_with_scope_cancellable;

    let package_fingerprints = lsp_user_macro_package_fingerprints(&parsed_ws);

    let mut sources: HashMap<PathBuf, String> = HashMap::new();
    for pkg in parsed_ws.packages.values() {
        for (k, v) in &pkg.sources {
            sources.insert(k.clone(), v.clone());
        }
    }
    let root_pkg = parsed_ws
        .packages
        .get(&parsed_ws.root)
        .expect("walk_with_overlay inserts the root package entry");
    let missing_deps = lsp_missing_materialized_dependencies(root_pkg);
    if !missing_deps.is_empty() {
        return Some(Err(AnalysisFailure::from_errors(missing_deps, sources)));
    }
    if cancel_token.is_cancelled() {
        return None;
    }

    // Phase 2: lower + resolve (no package-check cache skip — LSP always re-checks
    // so the position index is always fresh).
    let mut lowered: BTreeMap<PackageKey, package_collection::PackageEntry<Lowered>> =
        BTreeMap::new();
    let mut callable_declarations = BTreeMap::new();
    let mut surface_modules = BTreeMap::new();
    for (key, parsed_pkg) in &parsed_ws.packages {
        if cancel_token.is_cancelled() {
            return None;
        }
        if let Err(diag) = validate_source_package::<FullPipeline>(parsed_pkg) {
            return Some(Err(AnalysisFailure::from_error(diag, sources)));
        }
        let parsed_for_lowering = match force_parsed_package_bodies(parsed_pkg) {
            Ok(p) => p,
            Err(diag) => {
                return Some(Err(AnalysisFailure::from_error(diag, sources)));
            }
        };
        if cancel_token.is_cancelled() {
            return None;
        }
        let (lowered_pkg, package_callable_declarations) =
            match lower_and_resolve_full_lsp(&parsed_for_lowering, cancel_token) {
                Ok(Some(p)) => p,
                Ok(None) => return None,
                Err(diag) => {
                    return Some(Err(AnalysisFailure::from_error(diag, sources)));
                }
            };
        lowered.insert(key.clone(), lowered_pkg);
        callable_declarations.insert(key.clone(), package_callable_declarations);
        surface_modules.insert(key.clone(), parsed_for_lowering.modules);
    }
    if cancel_token.is_cancelled() {
        return None;
    }
    let lowered_workspace = PackageCollection {
        root: parsed_ws.root.clone(),
        packages: lowered,
    };

    // Build the file → module-path map before running the typer; the
    // lowered workspace has the module-path keys we need.
    let file_to_module = lsp_file_to_module(&lowered_workspace);

    // Phase 4: typecheck — collect elaborations instead of discarding
    // them, so the position index survives. The root package keeps both
    // its `Lowered` AST and its elaborations whole (the REPL `:normalize`
    // path partial-evaluates against both); any additional packages
    // contribute only their position index to the merged map.
    let mut merged_index = user_macro_memos.position_index();
    let root_key = lowered_workspace.root.clone();
    let mut root_package_lowered = None;
    for (key, entry) in &lowered_workspace.packages {
        if cancel_token.is_cancelled() {
            return None;
        }
        let inputs = prompt.and_then(|file| entry.package.prompt_inputs(file));
        let normalized = crate::pass::alpha_normalize::normalize_package(
            inputs.as_ref().unwrap_or(&entry.package),
        );
        let typecheck_scope = user_macro_memos.scope_for(
            key,
            package_fingerprints
                .get(key)
                .expect("fingerprinted every LSP package"),
            &normalized,
        );
        let checked = match check_normalized_package_collect_errors_with_scope_cancellable(
            normalized,
            typecheck_scope,
            || cancel_token.is_cancelled(),
        )? {
            Ok(checked) => checked,
            Err(errors) => {
                return Some(Err(AnalysisFailure::from_errors(errors, sources)));
            }
        };
        if cancel_token.is_cancelled() {
            return None;
        }
        if *key == root_key {
            merged_index.merge(checked.elaborations().position_index().clone());
            root_package_lowered = Some(entry.package.clone());
        } else {
            merged_index.merge(checked.into_elaborations().into_position_index());
        }
    }

    let root_package_lowered =
        root_package_lowered.expect("workspace always contains its root package");
    let surface_tokens = lsp_surface_tokens(
        &parsed_ws,
        &surface_modules,
        None,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    let import_aliases = lsp_import_aliases(
        &parsed_ws,
        &surface_modules,
        &sources,
        &surface_tokens,
        cancel_token,
    )?;
    lsp_retain_source_written_binders(
        &surface_tokens,
        &import_aliases,
        &sources,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    lsp_record_surface_declaration_positions(
        &parsed_ws,
        &lowered_workspace,
        &surface_tokens,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    lsp_record_rec_group_positions(
        &surface_modules,
        &lowered_workspace,
        &sources,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    lsp_record_block_positions(
        &surface_modules,
        &callable_declarations,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    lsp_reconcile_call_presentations(
        &surface_modules,
        &file_to_module,
        &mut merged_index,
        cancel_token,
    )?;
    lsp_record_callable_declaration_positions(
        &parsed_ws,
        &callable_declarations,
        &lowered_workspace,
        &mut merged_index,
        cancel_token,
    )?;
    if cancel_token.is_cancelled() {
        return None;
    }
    let warnings = crate::unused_code::source_warnings(
        surface_modules
            .get(&root_key)
            .expect("root source modules were retained"),
        &sources,
        &callable_declarations
            .get(&root_key)
            .expect("root source decisions were retained")
            .operator_uses,
        || cancel_token.is_cancelled(),
    )?;

    Some(Ok(LspAnalysis {
        position_index: merged_index,
        import_aliases,
        file_to_module,
        sources,
        root_package_lowered,
        warnings,
    }))
}

/// Force/lower the focused module's already-selected, sorted closure without
/// letting worker completion order affect diagnostics or publish a partial
/// package. Cancellation prevents queued work from starting; the caller checks
/// every result before merging a complete green batch, and its later token
/// check prevents a concurrently cancelled request from being published.
#[cfg(all(feature = "surface", feature = "lsp"))]
fn collect_cancellable_focused_forces<T, E>(
    force_targets: &[PackageModuleKey],
    cancel_token: &crate::lsp::cancel::CancellationToken,
    force: impl Fn(&PackageModuleKey) -> Result<T, E> + Send + Sync,
) -> Option<Vec<Result<T, E>>>
where
    T: Send,
    E: Send,
{
    let results: Vec<Option<Result<T, E>>> = crate::maybe_par_iter!(force_targets)
        .map(|module_path| {
            if cancel_token.is_cancelled() {
                None
            } else {
                Some(force(module_path))
            }
        })
        .collect();
    if cancel_token.is_cancelled() || results.iter().any(Option::is_none) {
        return None;
    }
    Some(
        results
            .into_iter()
            .map(|result| result.expect("checked every focused force result for cancellation"))
            .collect(),
    )
}

/// LSP-focused variant of [`analyze_workspace_at_with_overlay_lsp`].
/// It walks and resolves the package graph as usual, but forces and
/// typechecks only the module that owns `focus_file`. Typed requests
/// that need single-module facts (hover, definition, completion
/// details) can use this as a fast freshness shard while full-package
/// diagnostics are still debounced or blocked on sibling bodies.
#[cfg(all(feature = "surface", feature = "lsp"))]
pub fn analyze_module_at_with_overlay_lsp(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    focus_file: &Path,
) -> Result<LspAnalysis, AnalysisFailure> {
    let cancel_token = crate::lsp::cancel::CancellationToken::new();
    analyze_module_at_with_overlay_lsp_cancellable(root, overlay, focus_file, &cancel_token)
        .expect("uncancelled focused LSP analysis cannot be cancelled")
}

#[cfg(all(feature = "surface", feature = "lsp"))]
pub(crate) fn analyze_module_at_with_overlay_lsp_cancellable(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    focus_file: &Path,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    let memos = LspUserMacroMemos::default();
    analyze_module_at_with_overlay_lsp_cancellable_with_memos(
        root,
        overlay,
        focus_file,
        cancel_token,
        &memos,
    )
}

#[cfg(all(feature = "surface", feature = "lsp"))]
pub(crate) fn analyze_module_at_with_overlay_lsp_cancellable_with_memos(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    focus_file: &Path,
    cancel_token: &crate::lsp::cancel::CancellationToken,
    user_macro_memos: &LspUserMacroMemos,
) -> Option<Result<LspAnalysis, AnalysisFailure>> {
    use crate::ast::Lowered;

    if cancel_token.is_cancelled() {
        return None;
    }

    let parsed_ws = match package_collection::walk_with_overlay(root, overlay) {
        Ok(w) => w,
        Err((walk_err, partial_sources)) => {
            let mut sources: HashMap<PathBuf, String> = HashMap::new();
            for (k, v) in partial_sources {
                sources.insert(k, v);
            }
            if let package_collection::WalkError::Parse {
                path, source_text, ..
            } = &walk_err
            {
                sources.insert(path.clone(), source_text.clone());
            }
            let diag = walk_err.into_located();
            return Some(Err(AnalysisFailure::from_error(diag, sources)));
        }
    };
    if cancel_token.is_cancelled() {
        return None;
    }
    let package_fingerprints = lsp_user_macro_package_fingerprints(&parsed_ws);

    let mut sources: HashMap<PathBuf, String> = HashMap::new();
    for pkg in parsed_ws.packages.values() {
        for (k, v) in &pkg.sources {
            sources.insert(k.clone(), v.clone());
        }
    }
    let root_pkg = parsed_ws
        .packages
        .get(&parsed_ws.root)
        .expect("walk_with_overlay inserts the root package entry");
    let missing_deps = lsp_missing_materialized_dependencies(root_pkg);
    if !missing_deps.is_empty() {
        return Some(Err(AnalysisFailure::from_errors(missing_deps, sources)));
    }
    if cancel_token.is_cancelled() {
        return None;
    }

    let focus_path = crate::lsp::util::source_identity(focus_file)
        .map(|p| p.path)
        .unwrap_or_else(|_| focus_file.into());
    let cache_state = TypedCacheState::disabled(FullPipeline::CACHE_TAG);
    let mut lowered_workspace = PackageCollection {
        root: parsed_ws.root.clone(),
        packages: BTreeMap::new(),
    };
    let mut summaries: BTreeMap<
        PackageKey,
        (
            crate::pass::full::FullLoweringContext,
            PackageSummary<Lowered>,
        ),
    > = BTreeMap::new();
    let mut target: Option<(PackageKey, PackageModuleKey)> = None;

    for (key, parsed_pkg) in &parsed_ws.packages {
        if cancel_token.is_cancelled() {
            return None;
        }
        let (context, summary) =
            match build_package_summary::<FullPipeline>(key, parsed_pkg, &cache_state, None, false)
            {
                Ok(value) => value,
                Err(diag) => {
                    return Some(Err(AnalysisFailure::from_error(diag, sources.clone())));
                }
            };
        if cancel_token.is_cancelled() {
            return None;
        }

        let package_name = parsed_pkg
            .package_file
            .as_ref()
            .map(|e| PackageName::new(e.package_name.clone()));
        for (file_path, module) in &parsed_pkg.modules {
            if file_path == &focus_path {
                target = Some((
                    key.clone(),
                    package_storage_module_path(module, package_name.as_ref()),
                ));
                break;
            }
        }

        lowered_workspace
            .packages
            .insert(key.clone(), summary.lowered.clone());
        summaries.insert(key.clone(), (context, summary));
    }

    let Some((target_key, target_module)) = target else {
        return analyze_workspace_at_with_overlay_lsp_cancellable_with_memos(
            root,
            overlay,
            cancel_token,
            user_macro_memos,
        );
    };
    if cancel_token.is_cancelled() {
        return None;
    }

    let parsed_pkg = parsed_ws
        .packages
        .get(&target_key)
        .expect("target key came from parsed workspace");
    let (context, summary) = summaries
        .get_mut(&target_key)
        .expect("target key has a package summary");
    let package_name = parsed_pkg
        .package_file
        .as_ref()
        .map(|e| PackageName::new(e.package_name.clone()));
    let callable_declarations = BTreeMap::from([(
        target_key.clone(),
        context.try_lsp_source_declarations(Some(target_module.as_str()), || {
            cancel_token.is_cancelled()
        })?,
    )]);
    let mut surface_modules = BTreeMap::new();
    if let Some((file_path, module)) = parsed_pkg.modules.iter().find(|(_, module)| {
        package_storage_module_path(module, package_name.as_ref()) == target_module
    }) {
        let forced = match parsed_pkg.lazy_modules.get(file_path) {
            Some(lazy) => lazy.force_all().ok(),
            None => Some(module.clone()),
        };
        if let Some(forced) = forced {
            surface_modules.insert(target_key.clone(), vec![(file_path.clone(), forced)]);
        }
    }
    let force_targets: Vec<_> =
        same_package_dependency_closure(&target_module, parsed_pkg, package_name.as_ref())
            .into_iter()
            .collect();
    let forced_results =
        collect_cancellable_focused_forces(&force_targets, cancel_token, |module_path| {
            force_and_lower_module::<FullPipeline>(
                parsed_pkg,
                context,
                &summary.modules,
                module_path,
                SourceWarningSelection::NONE,
            )
        })?;
    if forced_results.iter().any(Result::is_err) {
        let diag = forced_results
            .into_iter()
            .find_map(Result::err)
            .expect("found a focused force error before selecting the first error");
        return Some(Err(AnalysisFailure::from_error(diag, sources.clone())));
    }
    for forced in forced_results {
        let forced = forced.expect("focused force errors returned before package update");
        summary
            .lowered
            .package
            .replace_module(forced.module_path.into_string(), forced.entry);
    }
    if cancel_token.is_cancelled() {
        return None;
    }
    let normalized = crate::pass::alpha_normalize::normalize_package(&summary.lowered.package);
    lowered_workspace
        .packages
        .insert(target_key.clone(), summary.lowered.clone());
    let entry = normalized
        .package()
        .module(target_module.as_str())
        .expect("focused module was forced into the package");
    let typecheck_scope = user_macro_memos.scope_for(
        &target_key,
        package_fingerprints
            .get(&target_key)
            .expect("fingerprinted every LSP package"),
        &normalized,
    );
    let typed = crate::pass::full::typecheck_module_collect_elaborations_with_typecheck_scope(
        target_module.as_str(),
        entry,
        normalized.package(),
        typecheck_scope,
    );
    let typed = match typed {
        Ok(typed) => typed,
        Err(errors) => return Some(Err(AnalysisFailure::from_errors(errors, sources.clone()))),
    };
    if cancel_token.is_cancelled() {
        return None;
    }

    let mut position_index = user_macro_memos.position_index();
    position_index.merge(typed.elaborations.position_index().clone());

    let file_to_module = lsp_file_to_module(&lowered_workspace);
    let focused_files = surface_modules
        .values()
        .flatten()
        .map(|(file_path, _)| file_path.clone())
        .collect::<HashSet<_>>();
    let surface_tokens = lsp_surface_tokens(
        &parsed_ws,
        &surface_modules,
        Some(&focused_files),
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    let import_aliases = lsp_import_aliases(
        &parsed_ws,
        &surface_modules,
        &sources,
        &surface_tokens,
        cancel_token,
    )?;
    lsp_retain_source_written_binders(
        &surface_tokens,
        &import_aliases,
        &sources,
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    lsp_record_surface_declaration_positions(
        &parsed_ws,
        &lowered_workspace,
        &surface_tokens,
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    lsp_record_rec_group_positions(
        &surface_modules,
        &lowered_workspace,
        &sources,
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    lsp_record_callable_declaration_positions(
        &parsed_ws,
        &callable_declarations,
        &lowered_workspace,
        &mut position_index,
        cancel_token,
    )?;
    lsp_record_block_positions(
        &surface_modules,
        &callable_declarations,
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    lsp_reconcile_call_presentations(
        &surface_modules,
        &file_to_module,
        &mut position_index,
        cancel_token,
    )?;
    lsp_record_missing_declaration_sites(
        &parsed_ws,
        &lowered_workspace,
        &mut position_index,
        cancel_token,
    )?;

    let root_key = lowered_workspace.root.clone();
    let root_package_lowered = lowered_workspace
        .packages
        .get(&root_key)
        .expect("workspace always contains its root package")
        .package
        .clone();
    Some(Ok(LspAnalysis {
        position_index,
        import_aliases,
        file_to_module,
        sources,
        root_package_lowered,
        warnings: Vec::new(),
    }))
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_missing_materialized_dependencies(parsed: &ParsedPackage) -> Vec<LocatedError> {
    parsed
        .dep_files
        .iter()
        .filter_map(|(dep_file_path, dependency)| {
            let dep_dir = parsed
                .root_dir
                .join(crate::file_kind::REMAPPED)
                .join(&dependency.name);
            let has_materialized_module = parsed.modules.iter().any(|(file_path, module)| {
                module
                    .path
                    .segments
                    .first()
                    .is_some_and(|segment| segment.name == dependency.name)
                    && file_path.starts_with(&dep_dir)
            });
            if has_materialized_module {
                return None;
            }
            let source_span = match &dependency.source.origin {
                crate::ast::SourceOrigin::Path { path_span, .. } => *path_span,
                crate::ast::SourceOrigin::Git(source) => source.url_span,
            };
            Some(LocatedError {
                file_path: dep_file_path.clone(),
                error: Error::dep(
                    source_span,
                    format!(
                        "dependency `{}` is declared but not materialized",
                        dependency.name
                    ),
                )
                .with_help(format!(
                    "run `kio dep fetch {}` to materialize the dependency",
                    dependency.name
                )),
            })
        })
        .collect()
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_user_macro_package_fingerprints(
    parsed_ws: &package_collection::ParsedPackageCollection,
) -> BTreeMap<PackageKey, SourceHash> {
    parsed_ws
        .packages
        .iter()
        .map(|(key, parsed_pkg)| {
            let source_hash = crate::cache::package_check::source_hash(&parsed_pkg.sources);
            let mut h = blake3::Hasher::new();
            write_fingerprint_part(&mut h, b"lsp-user-macro-package");
            write_fingerprint_part(&mut h, source_hash.as_str().as_bytes());
            (
                key.clone(),
                SourceHash::new(h.finalize().to_hex().to_string()),
            )
        })
        .collect()
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lsp_file_to_module<P: crate::ast::Phase>(
    workspace: &PackageCollection<P>,
) -> BTreeMap<PathBuf, String> {
    let mut file_to_module = BTreeMap::new();
    for entry in workspace.packages.values() {
        for (module_path, mod_entry) in entry.package.modules() {
            // Preserve the path that supplied the checked bytes. Following a
            // source link here would disagree with the package and token maps.
            file_to_module.insert(mod_entry.file_path.clone(), module_path.to_owned());
        }
    }
    file_to_module
}

/// Result of [`analyze_root_typed_with_overlay`]: the root package's
/// fully-substituted and Prime-validated [`Package<Prime>`] paired
/// with the position index from the same typecheck.
///
/// The `kio repl` expression-query path consumes both: the typed
/// `Package<Prime>` carries the elaborated Kio' AST a query renders,
/// and the [`crate::pass::typecheck_full::PositionIndex`] carries the
/// per-node synthesized types `:t <expr>` reports.
#[cfg(all(feature = "surface", feature = "lsp"))]
pub struct RootTypedAnalysis {
    /// The root package, type-checked with every elaboration
    /// substituted in and validated as Prime — the same
    /// `Package<Prime>` the `kio build` path produces.
    #[cfg(not(feature = "repl-core"))]
    root_package: crate::prime::typer::ValidatedPrimePackage,
    /// The REPL retains the completed source and its exact runtime output.
    #[cfg(feature = "repl-core")]
    pub(crate) completed: crate::pass::typecheck_full::CompletedSourcePackage,
    /// The position-keyed index from the root package's typecheck:
    /// per-expression-node synthesized types keyed by
    /// `(module_path, Span)`.
    pub position_index: crate::pass::typecheck_full::PositionIndex,
}

#[cfg(all(feature = "surface", feature = "lsp"))]
impl RootTypedAnalysis {
    pub fn root_package(&self) -> &crate::prime::typer::ValidatedPrimePackage {
        #[cfg(feature = "repl-core")]
        {
            self.completed.runtime()
        }
        #[cfg(not(feature = "repl-core"))]
        {
            &self.root_package
        }
    }
}

/// Analyze the package at `root` with an overlay, returning the root
/// package's typed AST *and* its position index from one typecheck.
///
/// Like [`analyze_workspace_at_with_overlay_lsp`], but keeps the
/// substituted and validated [`Package<Prime>`] rather than discarding
/// it — the `kio repl` expression-query path needs the elaborated AST to
/// render an expression's Kio' form, and the position index to report
/// its type. Both come from the single typecheck this runs.
///
/// `overlay` redirects per-file reads to in-memory text (the REPL
/// populates it with a synthetic module body wrapping the queried
/// expression); an empty overlay reads every file from disk.
#[cfg(all(feature = "surface", feature = "lsp"))]
pub fn analyze_root_typed_with_overlay(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
) -> Result<RootTypedAnalysis, AnalysisFailure> {
    analyze_typed_overlay(root, overlay, None)
}

#[cfg(feature = "repl-core")]
pub(crate) fn analyze_prompt_expression(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    file: &Path,
) -> Result<RootTypedAnalysis, AnalysisFailure> {
    analyze_typed_overlay(root, overlay, Some(file))
}

#[cfg(all(feature = "surface", feature = "lsp"))]
struct LoweredOverlay {
    workspace: PackageCollection<crate::ast::Lowered>,
    sources: HashMap<PathBuf, String>,
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lower_typed_overlay(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
) -> Result<LoweredOverlay, AnalysisFailure> {
    use crate::ast::Lowered;

    // Phase 1: walk + parse.
    let parsed_ws = match package_collection::walk_with_overlay(root, overlay) {
        Ok(w) => w,
        Err((walk_err, partial_sources)) => {
            let mut sources: HashMap<PathBuf, String> = HashMap::new();
            for (k, v) in partial_sources {
                sources.insert(k, v);
            }
            if let package_collection::WalkError::Parse {
                path, source_text, ..
            } = &walk_err
            {
                sources.insert(path.clone(), source_text.clone());
            }
            let diag = walk_err.into_located();
            return Err(AnalysisFailure::from_error(diag, sources));
        }
    };

    let mut sources: HashMap<PathBuf, String> = HashMap::new();
    for pkg in parsed_ws.packages.values() {
        for (k, v) in &pkg.sources {
            sources.insert(k.clone(), v.clone());
        }
    }

    // Phase 2: lower + resolve.
    let mut lowered: BTreeMap<PackageKey, package_collection::PackageEntry<Lowered>> =
        BTreeMap::new();
    for (key, parsed_pkg) in &parsed_ws.packages {
        if let Err(diag) = validate_source_package::<FullPipeline>(parsed_pkg) {
            return Err(AnalysisFailure::from_error(diag, sources));
        }
        let parsed_for_lowering = match force_parsed_package_bodies(parsed_pkg) {
            Ok(p) => p,
            Err(diag) => {
                return Err(AnalysisFailure::from_error(diag, sources));
            }
        };
        let lowered_pkg = match lower_and_resolve::<FullPipeline>(&parsed_for_lowering) {
            Ok(p) => p,
            Err(diag) => {
                return Err(AnalysisFailure::from_error(diag, sources));
            }
        };
        lowered.insert(key.clone(), lowered_pkg);
    }
    Ok(LoweredOverlay {
        workspace: PackageCollection {
            root: parsed_ws.root,
            packages: lowered,
        },
        sources,
    })
}

#[cfg(all(test, feature = "repl-core"))]
thread_local! {
    pub(crate) static PROMPT_PACKAGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The same lowered workspace and normalized root must travel with the
/// focused result. A position index alone cannot authorize evaluation.
#[cfg(feature = "repl-core")]
pub(crate) struct PreparedExpression {
    lowered: LoweredOverlay,
    check: crate::pass::typecheck_full::FocusedCheck,
}

#[cfg(feature = "repl-core")]
impl PreparedExpression {
    pub(crate) fn finish(self, file: &Path) -> Result<RootTypedAnalysis, AnalysisFailure> {
        finish_typed_overlay(self.lowered, Some(file), Some(self.check))
    }
}

#[cfg(feature = "repl-core")]
pub(crate) fn inspect_prompt_expression(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    file: &Path,
    wrapper: &str,
) -> Option<
    Result<
        (
            crate::pass::typecheck_full::PositionIndex,
            PreparedExpression,
        ),
        AnalysisFailure,
    >,
> {
    let lowered = match lower_typed_overlay(root, overlay) {
        Ok(lowered) => lowered,
        Err(error) => return Some(Err(error)),
    };
    let inputs = lowered.workspace.root_entry().package.prompt_inputs(file)?;
    Some(
        match crate::pass::typecheck_full::FocusedCheck::start(&inputs, file, wrapper)? {
            Ok((index, check)) => Ok((index, PreparedExpression { lowered, check })),
            Err(error) => Err(AnalysisFailure::from_error(
                LocatedError::new(file.to_owned(), error),
                lowered.sources,
            )),
        },
    )
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn analyze_typed_overlay(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    prompt: Option<&Path>,
) -> Result<RootTypedAnalysis, AnalysisFailure> {
    finish_typed_overlay(
        lower_typed_overlay(root, overlay)?,
        prompt,
        #[cfg(feature = "repl-core")]
        None,
    )
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn finish_typed_overlay(
    lowered: LoweredOverlay,
    prompt: Option<&Path>,
    #[cfg(feature = "repl-core")] mut focused: Option<crate::pass::typecheck_full::FocusedCheck>,
) -> Result<RootTypedAnalysis, AnalysisFailure> {
    use crate::pass::typecheck_full::check_package_preserving_normalization_collect_errors;

    let LoweredOverlay {
        workspace: lowered_workspace,
        sources,
    } = lowered;
    #[cfg(all(test, feature = "repl-core"))]
    PROMPT_PACKAGES.set(PROMPT_PACKAGES.get() + 1);
    // Keep the fully validated package for evaluation and the original
    // expression locations for tooling.
    let root_key = lowered_workspace.root.clone();
    let mut root_typed: Option<RootTypedAnalysis> = None;
    for (key, entry) in &lowered_workspace.packages {
        let check_entry = || {
            let inputs = prompt.and_then(|file| entry.package.prompt_inputs(file));
            check_package_preserving_normalization_collect_errors(
                inputs.as_ref().unwrap_or(&entry.package),
            )
        };
        #[cfg(feature = "repl-core")]
        let checked_package = if *key == root_key {
            focused
                .take()
                .map_or_else(check_entry, |check| check.finish())
        } else {
            check_entry()
        };
        #[cfg(not(feature = "repl-core"))]
        let checked_package = check_entry();
        let checked = match checked_package {
            Ok(checked) => checked,
            Err(errors) => {
                return Err(AnalysisFailure::from_errors(errors, sources));
            }
        };
        let completed = match checked.complete() {
            Ok(package) => package,
            Err(error) => {
                return Err(AnalysisFailure::from_error(error, sources));
            }
        };
        if *key == root_key {
            let position_index = completed
                .source()
                .checked()
                .elaborations()
                .position_index()
                .clone();
            root_typed = Some(RootTypedAnalysis {
                #[cfg(not(feature = "repl-core"))]
                root_package: completed.into_runtime(),
                #[cfg(feature = "repl-core")]
                completed,
                position_index,
            });
        }
    }

    Ok(root_typed.expect("workspace always contains its root package"))
}

/// Typed package produced by [`compile_workspace_with`].
///
/// `root_package` is `Option` because the `kio check` path
/// (`skip_ok = true`) skips re-typechecking a package whose
/// package-check cache is still valid. The `kio build` path passes
/// `skip_ok = false`, so it always sees `Some`.
pub struct TypedPackageCollection {
    pub(crate) operational_warnings: super::compilation_warnings::OperationalWarnings,
    pub(crate) warnings: Vec<crate::unused_code::PackageWarning>,
    pub root_key: PackageKey,
    pub root_package: Option<crate::prime::typer::ValidatedPrimePackage>,
}

impl TypedPackageCollection {
    pub(crate) fn emit_source_warnings(&self, policy: &WarningPolicy) {
        let mut output = String::new();
        self.write_source_warnings(&mut output, policy);
        eprint!("{output}");
    }

    pub(crate) fn write_source_warnings(&self, output: &mut String, policy: &WarningPolicy) {
        crate::unused_code::write_source_warnings(&self.warnings, output, policy);
    }
}

/// Structured analysis failure returned by [`analyze_workspace_at`]
/// and the `*_inner` variants of the workspace pipeline. Holds the
/// [`LocatedError`] values the pipeline produced at the earliest
/// failing phase plus the per-file source map the pipeline accumulated
/// up to that point.
///
/// CLI entry points wrap this through [`report_located`] (which
/// prints the primary diagnostic to stderr and returns the matching
/// exit code). In-process callers — notably the LSP server in
/// [`crate::lsp`] — consume every `LocatedError`: each maps to one LSP
/// `Diagnostic`, and the source map serves both the primary and exact related
/// files' `BytePos → Position` conversion.
#[derive(Debug)]
pub struct AnalysisFailure {
    pub errors: Vec<LocatedError>,
    pub sources: Box<HashMap<PathBuf, String>>,
}

impl AnalysisFailure {
    pub(crate) fn from_walk_error(
        error: package_collection::WalkError,
        partial_sources: std::collections::BTreeMap<PathBuf, String>,
    ) -> Self {
        let mut sources: HashMap<_, _> = partial_sources.into_iter().collect();
        if let package_collection::WalkError::Parse {
            path, source_text, ..
        } = &error
        {
            sources.insert(path.clone(), source_text.clone());
        }
        Self::from_error(error.into_located(), sources)
    }

    pub fn from_error(error: LocatedError, sources: HashMap<PathBuf, String>) -> Self {
        #[cfg(all(feature = "lsp", feature = "surface"))]
        let error = {
            let mut located = error;
            if let crate::error::Error::Parse(diag) = &located.error
                && diag.requires_current_fixes()
                && let Some(source) = sources.get(&located.file_path)
                && let Some(fix) = crate::pass::rec_headers::parameter_fix(diag.span, source)
            {
                located.error = located.error.with_fix(fix);
            }
            located
        };
        Self {
            errors: vec![error],
            sources: Box::new(sources),
        }
    }

    pub fn from_errors(errors: Vec<LocatedError>, sources: HashMap<PathBuf, String>) -> Self {
        let errors = canonical_analysis_errors(errors);
        Self {
            errors,
            sources: Box::new(sources),
        }
    }

    pub fn primary_error(&self) -> &LocatedError {
        self.errors
            .first()
            .expect("AnalysisFailure requires at least one located error")
    }
}

struct PackageStageResult<T> {
    key: PackageKey,
    result: Result<T, Vec<LocatedError>>,
}

enum PackageTypecheckOutcome {
    Skipped,
    RefreshedWarnings,
    Checked(Box<crate::prime::typer::ValidatedPrimePackage>),
}

struct PackagePipelineOutcome<P: crate::ast::Phase> {
    warnings: Vec<crate::unused_code::PackageWarning>,
    manifest_summary: Option<PackageEntry<P>>,
    typechecked: PackageTypecheckOutcome,
}

struct FrontendTiming {
    prepare: Duration,
    forced_modules: usize,
    typed_hits: usize,
    typed_misses: usize,
    package_check_lookup: Duration,
    typed_cache_lookup: Duration,
    typed_cache_store: Duration,
    lower_resolve: Duration,
    pipeline_typecheck: Duration,
    prime_validation: Duration,
    prime_stages: crate::prime::typer::PrimeValidationTiming,
    package_check_skipped: bool,
    import_body_type: Duration,
    summary_levels: usize,
    summary_max_width: usize,
    user_macro_timing: crate::pass::typecheck_core::UserMacroTimingSnapshot,
}

impl FrontendTiming {
    fn typecheck_total(&self) -> Duration {
        self.pipeline_typecheck + self.prime_validation
    }
}

struct FrontendWorkspaceTiming {
    walk: Duration,
    source_map: Duration,
    package_cache_state: Duration,
    typed_cache_state: Duration,
    packages: usize,
}

fn frontend_timing_log_enabled() -> bool {
    crate::timing::frontend_enabled()
}

fn log_frontend_workspace_timing_line(root_key: &PackageKey, timing: FrontendWorkspaceTiming) {
    eprintln!(
        "frontend-workspace-timing: {} walk_ms={:.3} source_map_ms={:.3} \
         package_cache_state_ms={:.3} typed_cache_state_ms={:.3} packages={}",
        root_key.package_name,
        duration_ms(timing.walk),
        duration_ms(timing.source_map),
        duration_ms(timing.package_cache_state),
        duration_ms(timing.typed_cache_state),
        timing.packages,
    );
}

fn frontend_timing_line(package_key: &PackageKey, timing: &FrontendTiming) -> String {
    format!(
        "frontend-timing: {} prepare_ms={:.3} forced_modules={} typed_hits={} \
         typed_misses={} package_check_lookup_ms={:.3} typed_cache_lookup_ms={:.3} \
         typed_cache_store_ms={:.3} lower_resolve_ms={:.3} typecheck_ms={:.3} \
         pipeline_typecheck_ms={:.3} prime_validation_ms={:.3} \
         prime_check_ms={:.3} prime_bake_ms={:.3} prime_finalize_ms={:.3} \
         package_check_skipped={} import_body_type_ms={:.3} summary_levels={} summary_max_width={} \
         user_macro_prepared_eval_ms={:.3} user_macro_prepared_hits={} \
         user_macro_prepared_misses={} user_macro_prepared_first_writes={} \
         user_macro_artifact_hits={} user_macro_artifact_misses={} \
         user_macro_artifact_first_writes={} \
         user_macro_template_eval_ms={:.3} \
         user_macro_template_replay_ms={:.3} \
         user_macro_template_memo_total_ms={:.3} \
         user_macro_template_batch_obligations={} user_macro_template_batch_unique={} \
         user_macro_template_batch_key_ms={:.3} user_macro_template_batch_compute_ms={:.3} \
         user_macro_template_batch_replay_loop_ms={:.3} \
         user_macro_template_batch_duplicates={}{}",
        package_key.package_name,
        duration_ms(timing.prepare),
        timing.forced_modules,
        timing.typed_hits,
        timing.typed_misses,
        duration_ms(timing.package_check_lookup),
        duration_ms(timing.typed_cache_lookup),
        duration_ms(timing.typed_cache_store),
        duration_ms(timing.lower_resolve),
        duration_ms(timing.typecheck_total()),
        duration_ms(timing.pipeline_typecheck),
        duration_ms(timing.prime_validation),
        duration_ms(timing.prime_stages.check),
        duration_ms(timing.prime_stages.bake),
        duration_ms(timing.prime_stages.finalize),
        usize::from(timing.package_check_skipped),
        duration_ms(timing.import_body_type),
        timing.summary_levels,
        timing.summary_max_width,
        duration_ms(timing.user_macro_timing.prepared_eval),
        timing.user_macro_timing.prepared_hits,
        timing.user_macro_timing.prepared_misses,
        timing.user_macro_timing.prepared_first_writes,
        timing.user_macro_timing.artifact_hits,
        timing.user_macro_timing.artifact_misses,
        timing.user_macro_timing.artifact_first_writes,
        duration_ms(timing.user_macro_timing.template_eval),
        duration_ms(timing.user_macro_timing.template_replay),
        duration_ms(timing.user_macro_timing.template_memo_total),
        timing.user_macro_timing.template_batch_obligations,
        timing.user_macro_timing.template_batch_unique,
        duration_ms(timing.user_macro_timing.template_batch_key),
        duration_ms(timing.user_macro_timing.template_batch_compute),
        duration_ms(timing.user_macro_timing.template_batch_replay_loop),
        timing
            .user_macro_timing
            .template_batch_obligations
            .saturating_sub(timing.user_macro_timing.template_batch_unique),
        user_macro_eval_timing_fields(&timing.user_macro_timing),
    )
}

fn log_frontend_timing_line(package_key: &PackageKey, timing: FrontendTiming) {
    eprintln!("{}", frontend_timing_line(package_key, &timing));
}

fn log_frontend_package_store_timing_line(package_key: &PackageKey, duration: Duration) {
    eprintln!(
        "frontend-package-cache-store-timing: {} package_check_store_ms={:.3}",
        package_key.package_name,
        duration_ms(duration),
    );
}

fn duration_ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(feature = "surface")]
fn user_macro_eval_timing_fields(
    timing: &crate::pass::typecheck_core::UserMacroTimingSnapshot,
) -> String {
    let eval = &timing.eval;
    format!(
        " user_macro_eval_root_ms={:.3} user_macro_eval_root_calls={} \
         user_macro_eval_expr_visits={} user_macro_eval_apply_ms={:.3} \
         user_macro_eval_apply_calls={} user_macro_eval_apply_generic_ms={:.3} \
         user_macro_eval_apply_generic_calls={} user_macro_eval_apply_atom_ms={:.3} \
         user_macro_eval_apply_atom_calls={} user_macro_eval_apply_fn_ms={:.3} \
         user_macro_eval_apply_fn_calls={} user_macro_eval_closure_apply_ms={:.3} \
         user_macro_eval_closure_apply_calls={} user_macro_eval_comptime_ms={:.3} \
         user_macro_eval_comptime_calls={} user_macro_eval_comptime_type_view_ms={:.3} \
         user_macro_eval_comptime_type_view_calls={} user_macro_eval_comptime_type_equal_ms={:.3} \
         user_macro_eval_comptime_type_equal_calls={} user_macro_eval_comptime_type_fold_ms={:.3} \
         user_macro_eval_comptime_type_fold_calls={} user_macro_eval_comptime_term_ms={:.3} \
         user_macro_eval_comptime_term_calls={} user_macro_eval_comptime_term_let_ms={:.3} \
         user_macro_eval_comptime_term_let_calls={} user_macro_eval_comptime_term_fn_ms={:.3} \
         user_macro_eval_comptime_term_fn_calls={} user_macro_eval_comptime_term_call_ms={:.3} \
         user_macro_eval_comptime_term_call_calls={} user_macro_eval_comptime_term_type_ms={:.3} \
         user_macro_eval_comptime_term_type_calls={} user_macro_eval_comptime_term_unit_ms={:.3} \
         user_macro_eval_comptime_term_unit_calls={} user_macro_eval_comptime_intrinsic_pair_ms={:.3} \
         user_macro_eval_comptime_intrinsic_pair_calls={} user_macro_eval_comptime_intrinsic_projection_ms={:.3} \
         user_macro_eval_comptime_intrinsic_projection_calls={} user_macro_eval_comptime_intrinsic_injection_ms={:.3} \
         user_macro_eval_comptime_intrinsic_injection_calls={} user_macro_eval_comptime_intrinsic_either_ms={:.3} \
         user_macro_eval_comptime_intrinsic_either_calls={} user_macro_eval_comptime_intrinsic_other_ms={:.3} \
         user_macro_eval_comptime_intrinsic_other_calls={} user_macro_eval_comptime_structural_recur_ms={:.3} \
         user_macro_eval_comptime_structural_recur_calls={} user_macro_eval_comptime_other_ms={:.3} \
         user_macro_eval_comptime_other_calls={} user_macro_eval_type_unfold_ms={:.3} \
         user_macro_eval_type_unfold_calls={} user_macro_eval_type_equiv_ms={:.3} \
         user_macro_eval_type_equiv_calls={} user_macro_eval_nf_eq_ms={:.3} \
         user_macro_eval_nf_eq_calls={} user_macro_eval_eta_contract_ms={:.3} \
         user_macro_eval_eta_contract_calls={} user_macro_eval_env_clones={} \
         user_macro_eval_closure_builds={} user_macro_eval_arg_vecs={} \
         user_macro_eval_arg_values={} user_macro_eval_capture_vecs={} \
         user_macro_eval_capture_values={} user_macro_eval_exact_memo_hits={} \
         user_macro_eval_exact_memo_misses={} user_macro_eval_exact_memo_key_skips={} \
         user_macro_eval_exact_memo_stores={} user_macro_eval_hot_functions={}",
        duration_ms(eval.root_eval),
        eval.root_eval_calls,
        eval.expr_visits,
        duration_ms(eval.apply),
        eval.apply_calls,
        duration_ms(eval.apply_generic),
        eval.apply_generic_calls,
        duration_ms(eval.apply_atom),
        eval.apply_atom_calls,
        duration_ms(eval.apply_fn),
        eval.apply_fn_calls,
        duration_ms(eval.closure_apply),
        eval.closure_apply_calls,
        duration_ms(eval.reflection),
        eval.reflection_calls,
        duration_ms(eval.reflection_type_view),
        eval.reflection_type_view_calls,
        duration_ms(eval.reflection_type_equal),
        eval.reflection_type_equal_calls,
        duration_ms(eval.reflection_type_fold),
        eval.reflection_type_fold_calls,
        duration_ms(eval.reflection_term),
        eval.reflection_term_calls,
        duration_ms(eval.reflection_term_let),
        eval.reflection_term_let_calls,
        duration_ms(eval.reflection_term_fn),
        eval.reflection_term_fn_calls,
        duration_ms(eval.reflection_term_call),
        eval.reflection_term_call_calls,
        duration_ms(eval.reflection_term_type),
        eval.reflection_term_type_calls,
        duration_ms(eval.reflection_term_unit),
        eval.reflection_term_unit_calls,
        duration_ms(eval.reflection_intrinsic_pair),
        eval.reflection_intrinsic_pair_calls,
        duration_ms(eval.reflection_intrinsic_projection),
        eval.reflection_intrinsic_projection_calls,
        duration_ms(eval.reflection_intrinsic_injection),
        eval.reflection_intrinsic_injection_calls,
        duration_ms(eval.reflection_intrinsic_either),
        eval.reflection_intrinsic_either_calls,
        duration_ms(eval.reflection_intrinsic_other),
        eval.reflection_intrinsic_other_calls,
        duration_ms(eval.reflection_structural_recur),
        eval.reflection_structural_recur_calls,
        duration_ms(eval.reflection_other),
        eval.reflection_other_calls,
        duration_ms(eval.type_unfold),
        eval.type_unfold_calls,
        duration_ms(eval.type_equiv),
        eval.type_equiv_calls,
        duration_ms(eval.nf_eq),
        eval.nf_eq_calls,
        duration_ms(eval.eta_contract),
        eval.eta_contract_calls,
        eval.env_clones,
        eval.closure_builds,
        eval.arg_vec_builds,
        eval.arg_vec_values,
        eval.capture_vec_builds,
        eval.capture_vec_values,
        eval.exact_call_memo_hits,
        eval.exact_call_memo_misses,
        eval.exact_call_memo_key_skips,
        eval.exact_call_memo_stores,
        format_eval_hot_functions(&eval.function_hotspots),
    )
}

#[cfg(feature = "surface")]
fn format_eval_hot_functions(hotspots: &[crate::normalization::EvalFunctionHotspot]) -> String {
    if hotspots.is_empty() {
        return "-".to_string();
    }
    hotspots
        .iter()
        .take(12)
        .map(|hotspot| {
            format!(
                "{}:{:.3}:{}",
                sanitize_timing_token(&hotspot.label),
                duration_ms(hotspot.duration),
                hotspot.calls
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(feature = "surface")]
fn sanitize_timing_token(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            ' ' | '\t' | '\n' | '\r' | ',' | '=' => '_',
            _ => ch,
        })
        .collect()
}

#[cfg(not(feature = "surface"))]
fn user_macro_eval_timing_fields(
    _timing: &crate::pass::typecheck_core::UserMacroTimingSnapshot,
) -> &'static str {
    ""
}

fn one_stage_error(error: LocatedError) -> Vec<LocatedError> {
    vec![error]
}

fn canonical_analysis_errors(mut errors: Vec<LocatedError>) -> Vec<LocatedError> {
    assert!(
        !errors.is_empty(),
        "AnalysisFailure requires at least one located error"
    );
    let earliest = errors
        .iter()
        .map(|error| error.error.exit_code().as_i32())
        .min()
        .expect("errors is non-empty");
    errors.retain(|error| error.error.exit_code().as_i32() == earliest);
    errors.sort_by(|a, b| {
        let (a_span, a_message) = a.error.diag();
        let (b_span, b_message) = b.error.diag();
        a.file_path
            .cmp(&b.file_path)
            .then_with(|| a_span.start.cmp(&b_span.start))
            .then_with(|| a_span.end.cmp(&b_span.end))
            .then_with(|| a_message.cmp(b_message))
    });
    errors
}

fn package_stage_errors<T>(results: &[PackageStageResult<T>]) -> Vec<LocatedError> {
    let mut errors: Vec<_> = results
        .iter()
        .flat_map(|result| {
            result.result.as_ref().err().into_iter().flat_map(|errors| {
                errors.iter().map(|error| {
                    let (span, _) = error.error.diag();
                    (
                        result.key.clone(),
                        error.file_path.clone(),
                        span,
                        LocatedError {
                            file_path: error.file_path.clone(),
                            error: error.error.clone(),
                        },
                    )
                })
            })
        })
        .collect();
    errors.sort_by(|a, b| {
        a.0.package_name
            .cmp(&b.0.package_name)
            .then_with(|| a.0.canonical_dir.cmp(&b.0.canonical_dir))
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.start.cmp(&b.2.start))
            .then_with(|| a.2.end.cmp(&b.2.end))
    });
    errors.into_iter().map(|(_, _, _, error)| error).collect()
}

#[cfg(test)]
#[cfg(all(feature = "surface", feature = "lsp"))]
mod ufcs_authentication_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_declaration_catalog_authenticates_paths_against_owning_package_root() {
        let directory = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(directory.path()).unwrap();
        std::fs::create_dir_all(root.join("src/nested")).unwrap();
        std::fs::write(root.join("probe.pkg.kio"), "pkg probe;").unwrap();
        std::fs::write(root.join("src/main.kio"), "mod main;").unwrap();
        let provider = root.join("src/nested/provider.kio");
        for (declared, expected) in [
            ("provider", None),
            ("nested/provider", Some("nested/provider")),
        ] {
            std::fs::write(
                &provider,
                format!("mod {declared}; pub fn chosen() {{ missing }}"),
            )
            .unwrap();
            let mut declarations = None;
            let result = analyze_workspace_at_with_overlay_lsp_with_declarations(
                &root,
                &package_collection::SourceOverlay::empty(),
                &crate::lsp::cancel::CancellationToken::new(),
                &LspUserMacroMemos::default(),
                &mut declarations,
            )
            .unwrap();
            assert!(result.is_err());
            let catalog = declarations.unwrap();
            assert_eq!(
                catalog.get(&root.join("src/main.kio")).map(String::as_str),
                Some("main")
            );
            assert_eq!(catalog.get(&provider).map(String::as_str), expected);
        }
    }

    fn key(name: &str) -> PackageKey {
        PackageKey {
            canonical_dir: PathBuf::from(format!("/{name}")),
            package_name: name.to_owned(),
        }
    }

    #[test]
    fn frontend_timing_formats_pipeline_and_prime_validation_split() {
        let timing = FrontendTiming {
            prepare: Duration::ZERO,
            forced_modules: 0,
            typed_hits: 0,
            typed_misses: 0,
            package_check_lookup: Duration::ZERO,
            typed_cache_lookup: Duration::ZERO,
            typed_cache_store: Duration::ZERO,
            lower_resolve: Duration::ZERO,
            pipeline_typecheck: Duration::from_micros(1_250),
            prime_validation: Duration::from_micros(2_500),
            prime_stages: crate::prime::typer::PrimeValidationTiming {
                check: Duration::from_micros(2_000),
                bake: Duration::from_micros(300),
                finalize: Duration::from_micros(100),
            },
            package_check_skipped: false,
            import_body_type: Duration::ZERO,
            summary_levels: 0,
            summary_max_width: 0,
            user_macro_timing: Default::default(),
        };

        let line = frontend_timing_line(&key("pkg"), &timing);
        assert!(
            line.contains(
                "typecheck_ms=3.750 pipeline_typecheck_ms=1.250 prime_validation_ms=2.500 \
                 prime_check_ms=2.000 prime_bake_ms=0.300 prime_finalize_ms=0.100"
            ),
            "the aggregate and exact stage split should remain adjacent and comparable: {line}"
        );
    }

    #[cfg(feature = "prime")]
    #[test]
    fn scheduled_package_assembly_reestablishes_alpha_normalization() {
        let parsed = crate::pass::parser::parse(
            "mod main;
             fn outer[A](seed: A) -> . {
                 let inner = .[A](value: A) { value };
                 ()
             }",
        )
        .expect("parse");
        let prime = crate::prime::lower::lower_module(parsed).expect("lower Kio'");
        let package = Package::build(
            Path::new(""),
            vec![(PathBuf::from("main.kio"), prime)],
            None,
        )
        .expect("build package");
        let normalized = crate::pass::alpha_normalize::normalize_package(&package);
        let (typed_modules, package_file) = package.into_parts();

        let assembled =
            assemble_scheduled_typecheck_package(normalized, typed_modules, package_file);
        let assembled_module = assembled
            .package()
            .module("main")
            .expect("main module")
            .module
            .clone();
        let [crate::ast::Item::FnDef(outer)] = assembled_module.items.as_slice() else {
            panic!("expected outer function");
        };
        let crate::ast::Expr::Let { value, .. } = &outer.body else {
            panic!("expected let body");
        };
        let crate::ast::Expr::FnExpr { sig, .. } = value.as_ref() else {
            panic!("expected inner function");
        };
        let [crate::ast::SignatureParam::Type(inner), ..] = sig.params.as_slice() else {
            panic!("expected inner type binder");
        };
        assert_eq!(inner.name, "A_n2");

        let repeated = assembled.renormalize_after(|package| package);
        assert_eq!(
            repeated
                .package()
                .module("main")
                .expect("main module")
                .module,
            assembled_module
        );
    }

    #[cfg(feature = "prime")]
    #[test]
    fn scheduled_typed_module_entry_indexes_the_transformed_module() {
        let parsed =
            crate::pass::parser::parse("mod main; fn keep() -> . { () }").expect("parse module");
        let module = crate::prime::lower::lower_module(parsed).expect("lower Kio'");
        let package = Package::build(
            Path::new(""),
            vec![(PathBuf::from("main.kio"), module)],
            None,
        )
        .expect("build package");
        let original = package.module("main").expect("main module");
        let mut transformed = original.module.clone();
        transformed.imports.push(crate::ast::Import {
            trailing_trivia: Vec::new(),
            kind: crate::ast::ImportKind::Qualified {
                path: crate::ast::ModulePath {
                    segments: vec![crate::ast::PathSegment::new(
                        "provider".to_owned(),
                        crate::span::Span::new(0, 0),
                    )],
                    span: crate::span::Span::new(0, 0),
                },
                alias: "_q0".to_owned(),
            },
            span: crate::span::Span::new(0, 0),
            leading_trivia: Vec::new(),
        });
        let typed = scheduled_typed_module_entry(original.file_path.clone(), transformed);
        let qualified = crate::pass::resolve::qualify_type_segments_in_entry(
            &[
                crate::ast::PathSegment::new("_q0".to_owned(), crate::span::Span::new(0, 0)),
                crate::ast::PathSegment::new("I32".to_owned(), crate::span::Span::new(0, 0)),
            ],
            &typed,
            &std::collections::HashMap::new(),
        );
        assert_eq!(
            qualified
                .iter()
                .map(crate::ast::PathSegment::as_str)
                .collect::<Vec<_>>(),
            vec!["provider", "I32"],
            "the scheduled entry must derive its scope from the transformed Prime module"
        );
    }

    #[cfg(all(feature = "surface", feature = "prime"))]
    #[test]
    fn scheduled_package_assembly_indexes_generated_prime_imports() {
        let temp = tempfile::tempdir().expect("temporary package");
        std::fs::write(temp.path().join("root.pkg.kio"), "pkg root;").expect("write package file");
        std::fs::create_dir_all(temp.path().join("src/pkg")).expect("create module directory");
        std::fs::write(
            temp.path().join("src/pkg/refl.kio"),
            "mod pkg/refl; import __comptime__; pub pure fn make_rep_impl(ct: __Comptime__, _rep_type: __Type__, ctor: __Checked_term__, _source: __Type__, _unit: __Checked_term__) -> __Checked_term__ { __term_call__(ct, __term_type__(ct, ctor), ctor, __term_unit__(ct)) } pub type Rep_payload = .; pub type { Rep: Rep_payload { pub mk; pub get; }; }; pub macro make_rep : [T] . -> Rep { captures (Rep, Rep.mk); impl make_rep_impl; }; fn keep() -> . { () }",
        )
        .expect("write macro module");
        std::fs::write(
            temp.path().join("src/pkg/main.kio"),
            "mod pkg/main; import pkg/refl {type Rep} import pkg/refl {macro make_rep} fn main() -> Rep { make_rep[.](()) }",
        )
        .expect("write consumer module");

        let typed = compile_workspace_at(temp.path(), false, false)
            .expect("the scheduled full pipeline compiles the package")
            .root_package
            .expect("skip_ok=false returns the typed root package");
        let main = typed.module("pkg/main").expect("main module");
        let generated_alias = main
            .module()
            .imports
            .iter()
            .find_map(|usage| match &usage.kind {
                crate::ast::ImportKind::Qualified { path, alias }
                    if path
                        .segments
                        .iter()
                        .map(crate::ast::PathSegment::as_str)
                        .eq(["pkg", "refl"]) =>
                {
                    Some(alias.as_str())
                }
                _ => None,
            })
            .expect("capture replay injects an exact provider import");
        let qualified = crate::pass::resolve::qualify_type_segments_in_entry(
            &[
                crate::ast::PathSegment::new(
                    generated_alias.to_owned(),
                    crate::span::Span::new(0, 0),
                ),
                crate::ast::PathSegment::new("Rep".to_owned(), crate::span::Span::new(0, 0)),
            ],
            main.entry(),
            &std::collections::HashMap::new(),
        );
        assert_eq!(
            qualified
                .iter()
                .map(crate::ast::PathSegment::as_str)
                .collect::<Vec<_>>(),
            vec!["pkg", "refl", "Rep"],
            "the scheduler must derive the scope from the transformed Prime module"
        );
    }

    /// `run` rejects unknown flags before any disk work, mirroring
    /// `kio test`. Positional selectors are accepted (per
    /// `specs/cli.md` § `kio check`).
    #[test]
    fn run_with_unknown_flag_returns_usage_exit() {
        assert_eq!(run(&["--bogus".to_owned()], false), ExitCode::Usage);
    }

    /// Help flags route through `Success` without touching disk.
    #[test]
    fn run_with_help_returns_success() {
        assert_eq!(run(&["-h".to_owned()], false), ExitCode::Success);
        assert_eq!(run(&["--help".to_owned()], false), ExitCode::Success);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    fn parsed_package_with_dependency(materialized: bool) -> ParsedPackage {
        let root_dir = PathBuf::from("/pkg");
        let dep_file = crate::ast::DependencyFile {
            name: "foo".to_owned(),
            source: crate::ast::SourceBlock {
                trailing_trivia: Vec::new(),
                origin: crate::ast::SourceOrigin::Path {
                    path: "../foo/foo.pkg.kio".to_owned(),
                    path_span: crate::span::Span::new(32, 52),
                    path_leading_trivia: Vec::new(),
                },
                span: crate::span::Span::new(21, 55),
                leading_trivia: Vec::new(),
            },
            rehost: Vec::new(),
            retype: Vec::new(),
            meta: crate::ast::Meta::new(crate::span::Span::new(0, 56)),
        };
        let modules = if materialized {
            vec![(
                root_dir.join("deps/remapped/foo/lib.kio"),
                crate::pass::parser::parse("mod foo/lib;\n").expect("parse module"),
            )]
        } else {
            Vec::new()
        };
        ParsedPackage {
            root_dir,
            modules,
            lazy_modules: BTreeMap::new(),
            package_file: None,
            dep_files: vec![(PathBuf::from("/pkg/foo.dep.kio"), dep_file)],
            sources: BTreeMap::new(),
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_missing_materialized_dependency_reports_dep_error() {
        let errors = lsp_missing_materialized_dependencies(&parsed_package_with_dependency(false));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].file_path, PathBuf::from("/pkg/foo.dep.kio"));
        let (span, message) = errors[0].error.diag();
        assert_eq!(span, crate::span::Span::new(32, 52));
        assert_eq!(message, "dependency `foo` is declared but not materialized");
        assert_eq!(
            errors[0].error.diagnostic().help(),
            Some("run `kio dep fetch foo` to materialize the dependency")
        );
        assert_eq!(errors[0].error.exit_code(), ExitCode::Dep);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_missing_materialized_dependency_accepts_materialized_module() {
        let errors = lsp_missing_materialized_dependencies(&parsed_package_with_dependency(true));
        assert!(
            errors.is_empty(),
            "materialized foo module should suppress diagnostic"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    fn analyze_lsp_source(source: &str) -> LspAnalysis {
        analyze_lsp_fixture(source).1
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    pub(super) fn analyze_lsp_fixture(source: &str) -> (tempfile::TempDir, LspAnalysis, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create package dir");
        std::fs::write(dir.path().join("src/pkg.kio"), "mod pkg;\n").expect("write root module");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n}\n",
        )
        .expect("write package file");
        if source.contains("import sequence {macro do}") {
            std::fs::write(
                dir.path().join("src/sequence.kio"),
                include_str!("../../../test-data/poc/macros/workdir/src/sequence.kio"),
            )
            .expect("write sequence provider");
        }
        let source_path = dir.path().join("src/pkg/main.kio");
        std::fs::write(&source_path, source).expect("write source");
        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &crate::package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let source_path = std::fs::canonicalize(source_path).expect("canonical source path");
        (dir, analysis, source_path)
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    const COPIED_RECEIVER_SOURCE: &str = concat!(
        "mod pkg/main; import sequence {macro do}\n",
        "type { Left: . { mk; get; }; };\n",
        "type { Right: . { mk; get; }; };\n",
        "type { Box[A]: A { mk; get; }; };\n",
        "fn pure[A](value: A) -> Box[A] { Box.mk(value) }\n",
        "fn choose_second[A](first: A, second: Right) -> Box[Right] {\n",
        "  do (.[A][B](value: Box[A], next: A -> Box[B]) -> Box[B] {\n",
        "    next(Box.get(value))\n",
        "  }) {\n",
        "    let first_value <- pure(first);\n",
        "    let second_value <- pure(second);\n",
        "    pure(second_value)\n",
        "  }\n",
        "}\n",
    );

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn copied_receiver_hover_and_inlay_use_the_written_type_binder() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{InlayHintLabel, Position, Range};

        let (_dir, analysis, path) = analyze_lsp_fixture(COPIED_RECEIVER_SOURCE);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, _dir.path()).expect("file URI");
        let start = COPIED_RECEIVER_SOURCE.find("Box.get(value)").unwrap() as u32;
        let lines = LineIndex::new(COPIED_RECEIVER_SOURCE);
        let value = lines.to_position(start + 8);
        let hover = crate::lsp::hover::handle_hover(
            &uri,
            &Position::new(value.line, value.character),
            &analysis,
            None,
        )
        .expect("written value has a type");
        let lsp_types::HoverContents::Markup(contents) = hover.contents else {
            panic!("hover is markup");
        };
        assert_eq!(contents.value, "```kio\nBox[A]\n```");
        let hints = crate::lsp::inlay_hints::handle_inlay_hints(
            &uri,
            &Range::new(Position::new(0, 0), Position::new(u32::MAX, 0)),
            &analysis,
            None,
        )
        .expect("typed hints");
        let end = lines.to_position(start + 7);
        let projector_hints = hints
            .iter()
            .filter(|hint| hint.position == Position::new(end.line, end.character))
            .collect::<Vec<_>>();
        assert_eq!(projector_hints.len(), 1);
        assert!(
            matches!(&projector_hints[0].label, InlayHintLabel::String(label) if label == "[A]")
        );
        let value_span = crate::span::Span::new(start + 8, start + 13);
        let checked_type = analysis
            .position_index
            .type_at("pkg/main", value_span)
            .expect("written value has a checked type");
        let crate::ast::Type::Path { segments, args, .. } = checked_type else {
            panic!("written value must retain its Box type: {checked_type:?}");
        };
        assert_eq!(
            segments.last().map(|segment| segment.name.as_str()),
            Some("Box")
        );
        let [crate::ast::Type::Path { segments, args, .. }] = args.as_slice() else {
            panic!("written Box must retain one type binder: {checked_type:?}");
        };
        assert!(args.is_empty());
        let [binder] = segments.as_slice() else {
            panic!("written Box binder must remain local: {checked_type:?}");
        };
        let binders = analysis
            .position_index
            .type_binders_at("pkg/main", value_span)
            .expect("written value has a checked binder scope");
        assert!(
            binder.name != "A" && binders.contains(&binder.name),
            "source presentation must leave the written value's checked binder intact: {checked_type:?}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn copied_receiver_has_no_inlay_at_a_generated_application() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{Position, Range};

        let (_dir, analysis, path) = analyze_lsp_fixture(COPIED_RECEIVER_SOURCE);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, _dir.path()).expect("file URI");
        let hints = crate::lsp::inlay_hints::handle_inlay_hints(
            &uri,
            &Range::new(Position::new(0, 0), Position::new(u32::MAX, 0)),
            &analysis,
            None,
        )
        .expect("typed hints");
        let end = LineIndex::new(COPIED_RECEIVER_SOURCE)
            .to_position(COPIED_RECEIVER_SOURCE.find("}) {").unwrap() as u32 + 1);
        assert!(
            !hints
                .iter()
                .any(|hint| hint.position == Position::new(end.line, end.character)),
            "the written receiver is a lambda, not a call: {hints:?}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn written_prefix_ufcs_and_immediate_lambda_hints_retain_all_slots() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{InlayHintLabel, Position, Range};
        let source = concat!(
            "mod pkg/main;\n",
            "fn pair[X][Y](x: X, y: Y) -> X { x }\n",
            "fn id[X](x: X) -> X { x }\n",
            "fn choose[X](left: X, right: X) -> X { left }\n",
            "op _ + _ { impl choose; };\n",
            "type { Pack <X>: X { mk; get; }; };\n",
            "fn controls[A](value: A) -> A {\n",
            "  let first = pair(value, value);\n",
            "  let second = value.>id;\n",
            "  let third = () + ();\n",
            "  (.[X](x: X) -> X { x })(value)\n",
            "}\n",
            "fn existential() -> . {\n",
            "  let .(<Hidden> payload) = Pack.get(Pack.mk(()));\n",
            "  ()\n",
            "}\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, dir.path()).expect("file URI");
        let hints = crate::lsp::inlay_hints::handle_inlay_hints(
            &uri,
            &Range::new(Position::new(0, 0), Position::new(u32::MAX, 0)),
            &analysis,
            None,
        )
        .expect("typed hints");
        let lines = LineIndex::new(source);
        for (marker, offset, expected) in [
            ("pair(value", 4, "[A][A]"),
            ("value.>id", 9, "[A]"),
            ("{ x })(value)", 5, "[A]"),
            ("() + ()", 7, "[.]"),
            ("Pack.mk(())", 7, "[.]"),
        ] {
            let end = lines.to_position((source.find(marker).unwrap() + offset) as u32);
            let labels = hints
                .iter()
                .filter(|hint| hint.position == Position::new(end.line, end.character))
                .map(|hint| match &hint.label {
                    InlayHintLabel::String(value) => value.as_str(),
                    _ => panic!("string hint"),
                })
                .collect::<Vec<_>>();
            assert_eq!(labels, [expected], "written {marker}: {hints:?}");
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn nested_do_preserves_written_receiver_factory_hints() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{InlayHintLabel, Position, Range};
        let source = concat!(
            "mod pkg/main; import sequence {macro do}\n",
            "type { Box[A]: A { mk; get; }; };\n",
            "fn pure[A](value: A) -> Box[A] { Box.mk(value) }\n",
            "fn factory[X](value: X) -> [A][B](Box[A] & (A -> Box[B])) -> Box[B] {\n",
            "  .[A][B](boxed: Box[A], next: A -> Box[B]) -> Box[B] { next(Box.get(boxed)) }\n",
            "}\n",
            "fn run() -> Box[.] {\n",
            "  do(factory(())) {\n",
            "    let first <- pure(());\n",
            "    do(factory(())) {\n",
            "      pure(());\n",
            "      let second <- pure(first);\n",
            "      pure(second)\n",
            "    }\n",
            "  }\n",
            "}\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, dir.path()).expect("file URI");
        let hints = crate::lsp::inlay_hints::handle_inlay_hints(
            &uri,
            &Range::new(Position::new(0, 0), Position::new(u32::MAX, 0)),
            &analysis,
            None,
        )
        .expect("typed hints");
        let lines = LineIndex::new(source);
        for (start, receiver) in source.match_indices("factory(())") {
            let written = lines.to_position((start + "factory".len()) as u32);
            let generated = lines.to_position((start + receiver.len()) as u32);
            let written_hints = hints
                .iter()
                .filter(|hint| hint.position == Position::new(written.line, written.character))
                .collect::<Vec<_>>();
            assert_eq!(written_hints.len(), 1, "{hints:?}");
            assert!(
                matches!(&written_hints[0].label, InlayHintLabel::String(label) if label == "[.]")
            );
            assert!(!hints.iter().any(|hint|
                hint.position == Position::new(generated.line, generated.character)
            ), "generated do receiver call: {hints:?}");
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_analysis_indexes_unused_callable_declaration_target_segments() {
        use crate::pass::typecheck_core::write_type;
        use crate::pass::typecheck_full::ResolvedBinder;

        lsp_callable_target_work_counters::reset();
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create package dir");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge {\n  pkg;\n  pkg/**;\n}\n",
        )
        .expect("write package file");
        std::fs::write(dir.path().join("src/pkg.kio"), "mod pkg;\n").expect("write root module");
        std::fs::write(
            dir.path().join("src/pkg/provider.kio"),
            concat!(
                "mod pkg/provider;\n",
                "\n",
                "import __comptime__;\n",
                "\n",
                "pub fn combine(left: ., right: .) -> . { left }\n",
                "pub fn empty() -> . { () }\n",
                "pub fn push(left: ., right: .) -> . { left }\n",
                "pub fn finish(value: .) -> . { value }\n",
                "pub pure fn macro_impl(ct: __Comptime__, _unit: __Checked_term__) -> __Checked_term__ {\n",
                "  __term_unit__(ct)\n",
                "}\n",
            ),
        )
        .expect("write provider module");
        let role_source = concat!(
            "mod pkg/roles;\n",
            "\n",
            "import __intrinsics__;\n",
            "\n",
            "op _ ^ _ { impl __fst__; };\n",
            "host type Early_bool role(bool);\n",
            "op _ %% _ { impl __if_then_else__; };\n",
            "host type Later_bool role(bool);\n",
            "op _ ** _ { impl __pair__; };\n",
        );
        std::fs::write(dir.path().join("src/pkg/roles.kio"), role_source)
            .expect("write role-order module");
        let source = concat!(
            "mod pkg/main;\n",
            "\n",
            "import pkg/provider as helper;\n",
            "import __intrinsics__;\n",
            "import __comptime__;\n",
            "\n",
            "op _ + _ { impl helper.combine; };\n",
            "op _ - _ { impl helper.combine; };\n",
            "op _ ** _ { impl __pair__; };\n",
            "op_var [* *] {\n",
            "  foldr helper.push helper.empty;\n",
            "  finalize helper.finish;\n",
            "};\n",
            "op_var [+ +] {\n",
            "  foldr __term_call__ __term_unit__;\n",
            "  finalize __term_type__;\n",
            "};\n",
            "macro unit : . -> . { impl helper.macro_impl; };\n",
            "\n",
            "pub fn run() -> . { let _combined = () + (); [* (), () *] }\n",
        );
        let source_path = dir.path().join("src/pkg/main.kio");
        std::fs::write(&source_path, source).expect("write consumer module");

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &crate::package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds without using any declaration");
        let module_path = analysis
            .file_to_module
            .get(&std::fs::canonicalize(source_path).expect("canonical consumer path"))
            .expect("consumer module path");

        let mut declaration_leaf_spans = HashMap::new();
        for target in ["combine", "empty", "push", "finish"] {
            let written = format!("helper.{target}");
            let mut leaf_spans = Vec::new();
            for (path_start, _) in source.match_indices(&written) {
                let qualifier_span =
                    crate::span::Span::new(path_start as u32, (path_start + "helper".len()) as u32);
                let leaf_start = path_start + "helper.".len();
                let leaf_span =
                    crate::span::Span::new(leaf_start as u32, (leaf_start + target.len()) as u32);
                leaf_spans.push(leaf_span);

                assert!(
                    matches!(
                        analysis.position_index.binder_at(module_path, qualifier_span),
                        Some(ResolvedBinder::QualifiedImport { alias }) if alias == "helper"
                    ),
                    "`{written}` must index its qualifier at the qualifier's exact source span"
                );
                assert!(
                    matches!(
                        analysis.position_index.binder_at(module_path, leaf_span),
                        Some(ResolvedBinder::Fn { module_path, name })
                            if module_path == "pkg/provider" && name == target
                    ),
                    "`{written}` must index its leaf as the resolved provider function"
                );
                assert!(
                    analysis
                        .position_index
                        .type_at(module_path, leaf_span)
                        .is_some(),
                    "`{written}` must expose its callable type at the leaf's exact source span"
                );
            }
            assert!(!leaf_spans.is_empty(), "callable declaration target");
            declaration_leaf_spans.insert(target, leaf_spans);
        }

        let macro_path = "helper.macro_impl";
        let macro_start = source.find(macro_path).expect("macro implementation path");
        let macro_leaf_start = macro_start + "helper.".len();
        let macro_leaf_span = crate::span::Span::new(
            macro_leaf_start as u32,
            (macro_leaf_start + "macro_impl".len()) as u32,
        );
        assert!(
            matches!(
                analysis.position_index.binder_at(module_path, macro_leaf_span),
                Some(ResolvedBinder::Fn { module_path, name })
                    if module_path == "pkg/provider" && name == "macro_impl"
            ),
            "the macro leaf must share the provider function's semantic identity"
        );
        let macro_path_span =
            crate::span::Span::new(macro_start as u32, (macro_start + macro_path.len()) as u32);
        assert!(
            analysis
                .position_index
                .type_at(module_path, macro_path_span)
                .is_some(),
            "the ordinary macro declaration typecheck retains its whole-path type"
        );

        let intrinsic_start = source.find("__pair__").expect("intrinsic target");
        let intrinsic_span = crate::span::Span::new(
            intrinsic_start as u32,
            (intrinsic_start + "__pair__".len()) as u32,
        );
        assert!(
            matches!(
                analysis.position_index.binder_at(module_path, intrinsic_span),
                Some(ResolvedBinder::Intrinsic { name }) if name == "__pair__"
            ),
            "an intrinsic declaration target must retain ordinary intrinsic identity"
        );
        assert!(
            analysis
                .position_index
                .type_at(module_path, intrinsic_span)
                .is_some(),
            "an intrinsic declaration target must expose its exact-leaf hover type"
        );
        assert_eq!(
            lsp_callable_target_work_counters::snapshot(),
            5,
            "repeated declaration targets must synthesize one scheme per semantic identity"
        );

        for target in ["__term_unit__", "__term_call__", "__term_type__"] {
            let start = source.find(target).expect("compile-time helper target");
            let span = crate::span::Span::new(start as u32, (start + target.len()) as u32);
            assert!(
                analysis
                    .position_index
                    .binder_at(module_path, span)
                    .is_none(),
                "`{target}` must match ordinary compile-time helper paths, which publish no binder identity"
            );
            assert!(
                analysis.position_index.type_at(module_path, span).is_some(),
                "`{target}` must expose its exact-leaf hover type"
            );
        }

        let conditional_start = role_source
            .find("__if_then_else__")
            .expect("conditionally specialized intrinsic target");
        let conditional_span = crate::span::Span::new(
            conditional_start as u32,
            (conditional_start + "__if_then_else__".len()) as u32,
        );
        assert!(matches!(
            analysis
                .position_index
                .binder_at("pkg/roles", conditional_span),
            Some(ResolvedBinder::Intrinsic { name }) if name == "__if_then_else__"
        ));
        let conditional_ty = analysis
            .position_index
            .type_at("pkg/roles", conditional_span)
            .expect("the intrinsic exposes its unspecialized public callable type");
        let mut rendered_conditional_ty = String::new();
        write_type(conditional_ty, &mut rendered_conditional_ty);
        assert!(
            matches!(conditional_ty, crate::ast::Type::Forall { body, .. }
                if matches!(body.as_ref(), crate::ast::Type::Forall { .. })),
            "the intrinsic target retains its Boolean and result type parameters: `{rendered_conditional_ty}`"
        );
        assert!(
            !rendered_conditional_ty.contains("Early_bool")
                && !rendered_conditional_ty.contains("Later_bool"),
            "unrelated role-bearing declarations must not select the intrinsic's Boolean type: `{rendered_conditional_ty}`"
        );

        let pair_start = role_source
            .find("__pair__")
            .expect("role-independent intrinsic target");
        let pair_span =
            crate::span::Span::new(pair_start as u32, (pair_start + "__pair__".len()) as u32);
        assert!(matches!(
            analysis.position_index.binder_at("pkg/roles", pair_span),
            Some(ResolvedBinder::Intrinsic { name }) if name == "__pair__"
        ));
        assert!(
            analysis
                .position_index
                .type_at("pkg/roles", pair_span)
                .is_some(),
            "a role-independent intrinsic remains hoverable after another Boolean-role declaration"
        );

        for ((entry_module, span), binder) in analysis.position_index.binders_iter() {
            if entry_module != module_path {
                continue;
            }
            let ResolvedBinder::Fn {
                module_path: owner,
                name,
            } = binder
            else {
                continue;
            };
            if owner != "pkg/provider" {
                continue;
            }
            let Some(expected_spans) = declaration_leaf_spans.get(name.as_str()) else {
                continue;
            };
            assert!(
                expected_spans.contains(span),
                "synthetic fixed/variadic operator calls must not publish helper references"
            );
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_macro_operator_target_retains_public_type_and_exact_macro_identity() {
        use crate::pass::typecheck_full::ResolvedBinder;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("example.pkg.kio"), "pkg example;\n").unwrap();
        let provider = "mod provider; import __comptime__;
            pure fn keep(_ct: __Comptime__, _type: __Type__, value: __Checked_term__) -> __Checked_term__ { value }
            pub macro echo : [A] A -> A { impl keep; }";
        std::fs::write(dir.path().join("src/provider.kio"), provider).unwrap();
        let path = dir.path().join("src/main.kio");
        for invocation in ["", " fn run() { (# ())() }"] {
            let source = format!(
                "mod main; import provider {{ macro echo }} op_macro # ._ {{ impl echo; }}{invocation}"
            );
            std::fs::write(&path, &source).unwrap();
            let analysis = analyze_workspace_at_with_overlay_lsp(
                dir.path(),
                &crate::package_collection::SourceOverlay::empty(),
            )
            .unwrap();
            let focused = analyze_module_at_with_overlay_lsp(
                dir.path(),
                &crate::package_collection::SourceOverlay::empty(),
                &path,
            )
            .unwrap();
            let module = &focused.file_to_module[&path.canonicalize().unwrap()];
            if invocation.is_empty() {
                assert!(
                    focused
                        .position_index
                        .binders_iter()
                        .all(|((owner, _), _)| owner == module),
                    "focused navigation retains remote targets without provider occurrences"
                );
            }
            let start = source.find("impl echo").unwrap() + "impl ".len();
            let span = crate::span::Span::new(start as u32, (start + "echo".len()) as u32);
            let declaration_start = provider.find("macro echo").unwrap() + "macro ".len();
            let declaration_span = crate::span::Span::new(
                declaration_start as u32,
                (declaration_start + "echo".len()) as u32,
            );
            for analysis in [&analysis, &focused] {
                let binder = analysis
                    .position_index
                    .binder_at(module, span)
                    .expect("resolved macro target");
                assert!(
                    matches!(binder, ResolvedBinder::Fn { module_path, name } if module_path == "provider" && name == "echo")
                );
                assert_eq!(
                    analysis
                        .position_index
                        .semantic_declaration_site(module, binder),
                    Some(("provider", declaration_span)),
                    "navigation follows the macro declaration, not its implementation"
                );
                let ty = analysis
                    .position_index
                    .type_at(module, span)
                    .expect("macro public type");
                let mut rendered = String::new();
                crate::pass::typecheck_core::write_type(ty, &mut rendered);
                assert!(!rendered.contains("__Checked_term__"), "{rendered}");
                assert!(rendered.contains("->"), "{rendered}");
            }
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_op_and_fold_identity_alias_heads_keep_alias_and_terminal_member_identities() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{GotoDefinitionResponse, Position, Range};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create package dir");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { pkg; pkg/**; }\n",
        )
        .expect("write package file");
        std::fs::write(dir.path().join("src/pkg.kio"), "mod pkg;\n").expect("write root module");
        let provider = concat!(
            "mod pkg/provider;\n",
            "rec {\n",
            "  pub type { Tag: . | Peer { pub mk; pub get; }; };\n",
            "  pub type { Peer: . | Tag { pub mk; pub get; }; };\n",
            "}\n",
        );
        let provider_path = dir.path().join("src/pkg/provider.kio");
        std::fs::write(&provider_path, provider).expect("write provider");
        let source = concat!(
            "mod pkg/main;\n",
            "import pkg/provider as imported;\n",
            "type Tag = imported.Tag;\n",
            "op _ + _ { impl Tag.mk; };\n",
            "op_var [* *] { foldr Tag.get Tag.mk; };\n",
        );
        let source_path = dir.path().join("src/pkg/main.kio");
        std::fs::write(&source_path, source).expect("write source");

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &crate::package_collection::SourceOverlay::empty(),
        )
        .expect("identity-alias callable declarations analyze");
        let source_path = std::fs::canonicalize(source_path).expect("canonical source");
        let provider_path = std::fs::canonicalize(provider_path).expect("canonical provider");
        let source_uri =
            crate::lsp::diagnostics::path_to_uri(&source_path, dir.path()).expect("source URI");
        let provider_uri =
            crate::lsp::diagnostics::path_to_uri(&provider_path, dir.path()).expect("provider URI");
        let source_lines = LineIndex::new(source);
        let provider_lines = LineIndex::new(provider);
        let to_range = |lines: &LineIndex, start: usize, name: &str| {
            let range = lines.to_range(crate::span::Span::new(
                start as u32,
                (start + name.len()) as u32,
            ));
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        let position = |lines: &LineIndex, start: usize| {
            let point = lines.to_position(start as u32);
            Position {
                line: point.line,
                character: point.character,
            }
        };

        let alias_decl = source.find("type Tag").expect("alias declaration") + "type ".len();
        let terminal_use =
            source.find("imported.Tag").expect("terminal type use") + "imported.".len();
        let op_head = source.find("impl Tag.mk").expect("op alias head") + "impl ".len();
        let base_head =
            source.find("foldr Tag.get Tag.mk").expect("fold base head") + "foldr Tag.get ".len();
        let step_head = source.find("foldr Tag.get").expect("fold step head") + "foldr ".len();
        let op_member = op_head + "Tag.".len();
        let base_member = base_head + "Tag.".len();
        let terminal_decl =
            provider.find("type { Tag").expect("terminal declaration") + "type { ".len();
        let mk_decl = provider.find("pub mk").expect("constructor declaration") + "pub ".len();

        let alias_definition = crate::lsp::definition::handle_definition(
            &source_uri,
            &position(&source_lines, op_head),
            &analysis,
            None,
            dir.path(),
        )
        .expect("op alias head definition");
        assert_eq!(
            alias_definition,
            GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: source_uri.clone(),
                range: to_range(&source_lines, alias_decl, "Tag"),
            })
        );
        let member_definition = crate::lsp::definition::handle_definition(
            &source_uri,
            &position(&source_lines, op_member),
            &analysis,
            None,
            dir.path(),
        )
        .expect("op terminal member definition");
        assert_eq!(
            member_definition,
            GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: provider_uri.clone(),
                range: to_range(&provider_lines, mk_decl, "mk"),
            })
        );

        let alias_refs = crate::lsp::references::handle_references(
            &source_uri,
            &position(&source_lines, op_head),
            true,
            &analysis,
            None,
            dir.path(),
        )
        .expect("alias references");
        let alias_ranges = alias_refs
            .iter()
            .filter(|location| location.uri == source_uri)
            .map(|location| location.range)
            .collect::<Vec<_>>();
        for start in [alias_decl, op_head, base_head, step_head] {
            assert!(alias_ranges.contains(&to_range(&source_lines, start, "Tag")));
        }
        assert!(!alias_ranges.contains(&to_range(&source_lines, terminal_use, "Tag")));
        assert!(!alias_refs.iter().any(|location| {
            location.uri == provider_uri
                && location.range == to_range(&provider_lines, terminal_decl, "Tag")
        }));

        let member_refs = crate::lsp::references::handle_references(
            &source_uri,
            &position(&source_lines, op_member),
            true,
            &analysis,
            None,
            dir.path(),
        )
        .expect("terminal member references");
        assert!(member_refs.iter().any(|location| {
            location.uri == provider_uri
                && location.range == to_range(&provider_lines, mk_decl, "mk")
        }));
        for start in [op_member, base_member] {
            assert!(member_refs.iter().any(|location| {
                location.uri == source_uri && location.range == to_range(&source_lines, start, "mk")
            }));
        }

        let alias_edit = crate::lsp::rename::handle_rename(
            &source_uri,
            &position(&source_lines, op_head),
            "Renamed",
            &analysis,
            None,
            dir.path(),
        )
        .expect("alias rename succeeds")
        .expect("alias rename edits");
        assert_eq!(
            alias_edit
                .changes
                .as_ref()
                .expect("plain alias edits")
                .len(),
            1
        );
        let alias_edits = alias_edit
            .changes
            .as_ref()
            .expect("plain alias edits")
            .get(&source_uri)
            .expect("source alias edits");
        assert_eq!(alias_edits.len(), 4);
        assert!(alias_edits.iter().all(|edit| edit.new_text == "Renamed"));
        assert!(
            !alias_edits
                .iter()
                .any(|edit| edit.range == to_range(&source_lines, terminal_use, "Tag"))
        );

        assert!(
            crate::lsp::rename::handle_prepare_rename(
                &source_uri,
                &position(&source_lines, op_member),
                &analysis,
                None,
            )
            .is_none(),
            "fixed member roles cannot prepare rename",
        );
        let error = crate::lsp::rename::handle_rename(
            &source_uri,
            &position(&source_lines, op_member),
            "construct",
            &analysis,
            None,
            dir.path(),
        )
        .expect_err("fixed member roles cannot be renamed");
        assert_eq!(error, "the identifier at the cursor cannot be renamed");
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_top_level_identity_covers_declarations_imports_and_callable_targets() {
        use crate::lsp::positions::LineIndex;
        use crate::pass::typecheck_full::ResolvedBinder;
        use lsp_types::{Position, Range};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { provider; consumer; }\n",
        )
        .expect("write package file");
        let provider = concat!(
            "mod provider;\n",
            "\n",
            "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
            "host fn supplied(value: .) -> .;\n",
            "\n",
            "pub fn combine(left: ., right: .) -> . { left }\n",
            "\n",
            "rec(loop) {\n",
            "  pub fn first(value: .) -> . { recur second(value) };\n",
            "  fn second(value: .) -> . { recur first(value) }\n",
            "}\n",
            "\n",
            "pub type { Wrap: . { pub mk; pub get; }; };\n",
            "fn keep_wrap(value: Wrap) -> Wrap { value }\n",
            "type { Mk: .; Get: .; };\n",
            "fn nominal_forms(mk: ., row: Get) -> Mk {\n",
            "  let _seen = Get.get(row);\n",
            "  Mk.mk(mk)\n",
            "}\n",
        );
        let provider_path = dir.path().join("src/provider.kio");
        std::fs::write(&provider_path, provider).expect("write provider");
        let consumer = concat!(
            "mod consumer;\n",
            "\n",
            "import provider {fn combine; fn first; type Wrap; fn supplied}\n",
            "op _ + _ { impl combine; };\n",
            "\n",
            "pub fn call() -> . { combine((), ()) }\n",
        );
        let consumer_path = dir.path().join("src/consumer.kio");
        std::fs::write(&consumer_path, consumer).expect("write consumer");
        for index in 0..32 {
            let module = format!("noise{index:02}");
            std::fs::write(
                dir.path().join(format!("src/{module}.kio")),
                format!("mod {module};\n\nfn keep() -> . {{ () }}\n"),
            )
            .expect("write unrelated provider-index control");
        }

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let provider_path = std::fs::canonicalize(provider_path).expect("canonical provider");
        let consumer_path = std::fs::canonicalize(consumer_path).expect("canonical consumer");
        let provider_module = analysis
            .file_to_module
            .get(&provider_path)
            .expect("provider module");
        let consumer_module = analysis
            .file_to_module
            .get(&consumer_path)
            .expect("consumer module");
        assert_eq!(provider_module, "provider");
        assert_eq!(consumer_module, "consumer");

        let name_span = |source: &str, needle: &str, prefix_len: usize, name: &str| {
            let start = source.find(needle).expect("named source token") + prefix_len;
            crate::span::Span::new(start as u32, (start + name.len()) as u32)
        };
        for (span, expected) in [
            (
                name_span(provider, "host fn loop", "host fn ".len(), "loop"),
                ResolvedBinder::HostEnvFn {
                    module_path: "provider".to_owned(),
                    name: "loop".to_owned(),
                },
            ),
            (
                name_span(provider, "host fn supplied", "host fn ".len(), "supplied"),
                ResolvedBinder::HostEnvFn {
                    module_path: "provider".to_owned(),
                    name: "supplied".to_owned(),
                },
            ),
            (
                name_span(provider, "fn combine", "fn ".len(), "combine"),
                ResolvedBinder::Fn {
                    module_path: "provider".to_owned(),
                    name: "combine".to_owned(),
                },
            ),
            (
                name_span(provider, "fn first", "fn ".len(), "first"),
                ResolvedBinder::Fn {
                    module_path: "provider".to_owned(),
                    name: "first".to_owned(),
                },
            ),
            (
                name_span(provider, "fn second", "fn ".len(), "second"),
                ResolvedBinder::Fn {
                    module_path: "provider".to_owned(),
                    name: "second".to_owned(),
                },
            ),
            (
                name_span(provider, "Wrap:", 0, "Wrap"),
                ResolvedBinder::Newtype {
                    module_path: "provider".to_owned(),
                    name: "Wrap".to_owned(),
                },
            ),
            (
                name_span(provider, "pub mk", "pub ".len(), "mk"),
                ResolvedBinder::NewtypeMember {
                    module_path: "provider".to_owned(),
                    newtype: "Wrap".to_owned(),
                    member: "mk".to_owned(),
                },
            ),
            (
                name_span(provider, "pub get", "pub ".len(), "get"),
                ResolvedBinder::NewtypeMember {
                    module_path: "provider".to_owned(),
                    newtype: "Wrap".to_owned(),
                    member: "get".to_owned(),
                },
            ),
        ] {
            let actual = analysis
                .position_index
                .binder_at(provider_module, span)
                .unwrap_or_else(|| panic!("missing declaration binder at {span:?}"));
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }

        let nominal_spans = [
            (name_span(provider, "Mk:", 0, "Mk"), "Mk"),
            (name_span(provider, "Get:", 0, "Get"), "Get"),
            (name_span(provider, "Get.get", 0, "Get"), "Get"),
            (name_span(provider, "Mk.mk", 0, "Mk"), "Mk"),
        ];
        for (span, expected) in &nominal_spans {
            assert!(matches!(
                analysis.position_index.binder_at(provider_module, *span),
                Some(ResolvedBinder::Newtype { module_path, name })
                    if module_path == "provider" && name.as_str() == *expected
            ));
        }

        let focused = analyze_module_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
            &provider_path,
        )
        .expect("focused provider analysis succeeds");
        assert!(
            focused
                .position_index
                .binders_iter()
                .all(|((module, _), _)| module == provider_module),
            "focused enrichment must not publish sibling-module positions"
        );
        for (span, expected) in &nominal_spans {
            assert!(matches!(
                focused.position_index.binder_at(provider_module, *span),
                Some(ResolvedBinder::Newtype { module_path, name })
                    if module_path == "provider" && name.as_str() == *expected
            ));
        }

        lsp_declaration_site_work_counters::reset();
        let focused_consumer = analyze_module_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
            &consumer_path,
        )
        .expect("focused consumer analysis succeeds");
        assert!(
            focused_consumer
                .position_index
                .binders_iter()
                .all(|((module, _), _)| module == consumer_module),
            "focused analysis must retain remote targets without publishing provider occurrences"
        );
        let import_start = consumer.find("combine").expect("selective function import");
        let import_span =
            crate::span::Span::new(import_start as u32, (import_start + "combine".len()) as u32);
        let imported = focused_consumer
            .position_index
            .binder_at(consumer_module, import_span)
            .expect("focused selective import retains semantic identity");
        assert!(matches!(
            imported,
            ResolvedBinder::Fn { module_path, name }
                if module_path == provider_module && name == "combine"
        ));
        let expected_combine_span = name_span(provider, "fn combine", "fn ".len(), "combine");
        assert_eq!(
            focused_consumer.position_index.declaration_site(imported),
            Some((provider_module.as_str(), expected_combine_span)),
            "focused and full analysis must resolve the same exact provider declaration"
        );
        assert_eq!(
            lsp_declaration_site_work_counters::snapshot(),
            lsp_declaration_site_work_counters::Counts {
                selective_probes: 4,
                declaration_probes: 4,
                provider_index_entries: 34,
                provider_lookups: 4,
                provider_tokenizations: 1,
                generated_label_map_builds: 0,
            },
            "provider lookup indexes modules once, resolves each target once, and tokenizes one provider once"
        );
        let provider_uri =
            crate::lsp::diagnostics::path_to_uri(&provider_path, dir.path()).expect("provider URI");
        let provider_lines = LineIndex::new(provider);
        for start in [
            provider.find("Get.get").expect("nominal projector") + "Get.".len(),
            provider.rfind("Mk.mk").expect("nominal constructor") + "Mk.".len(),
        ] {
            let cursor = provider_lines.to_position(start as u32);
            let position = Position {
                line: cursor.line,
                character: cursor.character,
            };
            assert!(
                crate::lsp::rename::handle_prepare_rename(
                    &provider_uri,
                    &position,
                    &analysis,
                    None,
                )
                .is_none(),
                "fixed members must not prepare an ordinary rename"
            );
            assert!(
                crate::lsp::rename::handle_rename(
                    &provider_uri,
                    &position,
                    "renamed",
                    &analysis,
                    None,
                    dir.path(),
                )
                .is_err(),
                "fixed members must reject an ordinary rename"
            );
        }

        let local_nominal_start = provider.rfind("Mk.mk").expect("local nominal use");
        let local_nominal_cursor = provider_lines.to_position(local_nominal_start as u32);
        let local_nominal_position = Position {
            line: local_nominal_cursor.line,
            character: local_nominal_cursor.character,
        };
        assert!(
            crate::lsp::definition::handle_definition(
                &provider_uri,
                &local_nominal_position,
                &analysis,
                None,
                dir.path(),
            )
            .is_some(),
            "a local nominal expression use must retain navigation identity"
        );
        assert!(
            crate::lsp::references::handle_references(
                &provider_uri,
                &local_nominal_position,
                true,
                &analysis,
                None,
                dir.path(),
            )
            .is_some_and(|locations| locations.len() >= 2),
            "a local nominal expression use must retain its declaration/reference set"
        );

        let local_nominal_without_cursor = crate::lsp::references::handle_references(
            &provider_uri,
            &local_nominal_position,
            false,
            &analysis,
            None,
            dir.path(),
        )
        .expect("local nominal references without declaration");
        let nominal_declaration_start = provider.find("Mk:").expect("local nominal declaration");
        let expected_declaration = provider_lines.to_range(crate::span::Span::new(
            nominal_declaration_start as u32,
            (nominal_declaration_start + "Mk".len()) as u32,
        ));
        let expected_use = provider_lines.to_range(crate::span::Span::new(
            local_nominal_start as u32,
            (local_nominal_start + "Mk".len()) as u32,
        ));
        let to_lsp_range = |range: crate::lsp::positions::LspRange| Range {
            start: Position {
                line: range.start.line,
                character: range.start.character,
            },
            end: Position {
                line: range.end.line,
                character: range.end.character,
            },
        };
        let expected_declaration = to_lsp_range(expected_declaration);
        let expected_use = to_lsp_range(expected_use);
        assert!(
            local_nominal_without_cursor
                .iter()
                .all(|location| location.range != expected_declaration),
            "includeDeclaration=false must omit the nominal declaration"
        );
        assert!(
            local_nominal_without_cursor
                .iter()
                .any(|location| location.range == expected_use),
            "includeDeclaration=false must preserve the queried nominal use"
        );
        let nominal_declaration_cursor =
            provider_lines.to_position(nominal_declaration_start as u32);
        let from_nominal_declaration = crate::lsp::references::handle_references(
            &provider_uri,
            &Position {
                line: nominal_declaration_cursor.line,
                character: nominal_declaration_cursor.character,
            },
            true,
            &analysis,
            None,
            dir.path(),
        )
        .expect("references queried from a nominal declaration");
        assert!(
            from_nominal_declaration
                .iter()
                .any(|location| location.range == expected_declaration),
            "a declaration query must include the nominal declaration"
        );
        assert!(
            from_nominal_declaration
                .iter()
                .any(|location| location.range == expected_use),
            "a declaration query must include ordinary expression uses"
        );

        let wrap_start = provider.find("Wrap:").expect("nominal declaration");
        let wrap_cursor = provider_lines.to_position(wrap_start as u32);
        let wrap_position = Position {
            line: wrap_cursor.line,
            character: wrap_cursor.character,
        };
        assert!(
            crate::lsp::rename::handle_prepare_rename(
                &provider_uri,
                &wrap_position,
                &analysis,
                None,
            )
            .is_some(),
            "newtype declarations with indexed type positions must prepare rename"
        );
        let wrap_edit = crate::lsp::rename::handle_rename(
            &provider_uri,
            &wrap_position,
            "Renamed",
            &analysis,
            None,
            dir.path(),
        )
        .expect("newtype rename succeeds")
        .expect("newtype rename produces edits");
        let wrap_consumer_uri =
            crate::lsp::diagnostics::path_to_uri(&consumer_path, dir.path()).expect("consumer URI");
        assert_eq!(
            wrap_edit
                .changes
                .as_ref()
                .expect("plain newtype edits")
                .get(&provider_uri)
                .map(Vec::len),
            Some(3)
        );
        assert_eq!(
            wrap_edit
                .changes
                .as_ref()
                .expect("plain newtype edits")
                .get(&wrap_consumer_uri)
                .map(Vec::len),
            Some(1)
        );
        assert!(
            wrap_edit
                .changes
                .as_ref()
                .expect("plain newtype edits")
                .values()
                .flatten()
                .all(|edit| edit.new_text == "Renamed")
        );

        let import_start = consumer
            .find("import provider {fn combine")
            .expect("selective import")
            + "import provider {fn ".len();
        let imported = [
            (
                "combine",
                import_start,
                ResolvedBinder::Fn {
                    module_path: "provider".to_owned(),
                    name: "combine".to_owned(),
                },
            ),
            (
                "first",
                consumer.find("first").expect("first import"),
                ResolvedBinder::Fn {
                    module_path: "provider".to_owned(),
                    name: "first".to_owned(),
                },
            ),
            (
                "Wrap",
                consumer.find("Wrap").expect("Wrap import"),
                ResolvedBinder::Newtype {
                    module_path: "provider".to_owned(),
                    name: "Wrap".to_owned(),
                },
            ),
            (
                "supplied",
                consumer.find("supplied").expect("supplied import"),
                ResolvedBinder::HostEnvFn {
                    module_path: "provider".to_owned(),
                    name: "supplied".to_owned(),
                },
            ),
        ];
        for (name, start, expected) in imported {
            let span = crate::span::Span::new(start as u32, (start + name.len()) as u32);
            let actual = analysis
                .position_index
                .binder_at(consumer_module, span)
                .unwrap_or_else(|| panic!("missing selective import binder for {name}"));
            assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
        }

        let target_start = consumer.find("impl combine").expect("operator target") + "impl ".len();
        let target_span =
            crate::span::Span::new(target_start as u32, (target_start + "combine".len()) as u32);
        let call_start = consumer.rfind("combine").expect("ordinary call");
        let call_span =
            crate::span::Span::new(call_start as u32, (call_start + "combine".len()) as u32);
        for span in [target_span, call_span] {
            assert!(matches!(
                analysis.position_index.binder_at(consumer_module, span),
                Some(ResolvedBinder::Fn { module_path, name })
                    if module_path == "provider" && name == "combine"
            ));
        }

        let uri =
            crate::lsp::diagnostics::path_to_uri(&consumer_path, dir.path()).expect("consumer URI");
        let line_index = LineIndex::new(consumer);
        let cursor = line_index.to_position(call_span.start + 1);
        let edit = crate::lsp::rename::handle_rename(
            &uri,
            &Position {
                line: cursor.line,
                character: cursor.character,
            },
            "joined",
            &analysis,
            None,
            dir.path(),
        )
        .expect("rename succeeds")
        .expect("rename produces edits");
        let to_range = |source: &str, span| {
            let range = LineIndex::new(source).to_range(span);
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        assert_eq!(
            edit.changes
                .as_ref()
                .expect("plain workspace changes")
                .get(&provider_uri),
            Some(&vec![lsp_types::TextEdit {
                range: to_range(
                    provider,
                    name_span(provider, "fn combine", "fn ".len(), "combine")
                ),
                new_text: "joined".to_owned(),
            }])
        );
        let mut consumer_edits = edit
            .changes
            .as_ref()
            .expect("plain workspace changes")
            .get(&uri)
            .expect("consumer edits")
            .to_vec();
        consumer_edits.sort_by_key(|edit| (edit.range.start.line, edit.range.start.character));
        let mut expected_consumer_edits = [
            crate::span::Span::new(import_start as u32, (import_start + "combine".len()) as u32),
            target_span,
            call_span,
        ]
        .into_iter()
        .map(|span| lsp_types::TextEdit {
            range: to_range(consumer, span),
            new_text: "joined".to_owned(),
        })
        .collect::<Vec<_>>();
        expected_consumer_edits
            .sort_by_key(|edit| (edit.range.start.line, edit.range.start.character));
        assert_eq!(consumer_edits, expected_consumer_edits);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_references_exclude_semantic_top_level_declarations() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{Position, Range};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { provider; consumer; }\n",
        )
        .expect("write package file");
        let provider = concat!(
            "mod provider;\n",
            "\n",
            "pub fn combine(left: ., right: .) -> . { left }\n",
            "pub type { Wrap: . { pub mk; pub get; }; };\n",
            "type { Mark: .; };\n",
            "fn mark_value(mark: .) -> Mark { Mark.mk(mark) }\n",
        );
        let provider_path = dir.path().join("src/provider.kio");
        std::fs::write(&provider_path, provider).expect("write provider");
        let consumer = concat!(
            "mod consumer;\n",
            "\n",
            "import provider {fn combine; type Wrap}\n",
            "pub fn call() -> . { combine((), ()) }\n",
            "pub fn call_again() -> . { combine((), ()) }\n",
            "pub fn make_wrap() -> Wrap { Wrap.mk(()) }\n",
            "pub fn make_wrap_again() -> Wrap { Wrap.mk(()) }\n",
        );
        let consumer_path = dir.path().join("src/consumer.kio");
        std::fs::write(&consumer_path, consumer).expect("write consumer");

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let provider_path = std::fs::canonicalize(provider_path).expect("canonical provider");
        let consumer_path = std::fs::canonicalize(consumer_path).expect("canonical consumer");
        let provider_uri =
            crate::lsp::diagnostics::path_to_uri(&provider_path, dir.path()).expect("provider URI");
        let consumer_uri =
            crate::lsp::diagnostics::path_to_uri(&consumer_path, dir.path()).expect("consumer URI");

        let references_at = |request_uri: &lsp_types::Uri,
                             source: &str,
                             start: usize,
                             include_declaration: bool| {
            let cursor = LineIndex::new(source).to_position(start as u32 + 1);
            crate::lsp::references::handle_references(
                request_uri,
                &Position {
                    line: cursor.line,
                    character: cursor.character,
                },
                include_declaration,
                &analysis,
                None,
                dir.path(),
            )
            .expect("semantic references")
        };
        let range = |source: &str, start: usize, name: &str| {
            let range = LineIndex::new(source).to_range(crate::span::Span::new(
                start as u32,
                (start + name.len()) as u32,
            ));
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        let assert_declaration_policy =
            |declaration_start: usize,
             use_start: usize,
             name: &str,
             expected_uses: usize,
             request_uri: &lsp_types::Uri,
             request_source: &str| {
                let declaration_range = range(provider, declaration_start, name);
                let use_range = range(request_source, use_start, name);

                let without = references_at(request_uri, request_source, use_start, false);
                assert_eq!(without.len(), expected_uses);
                assert!(without.iter().all(|location| {
                    location.uri != provider_uri || location.range != declaration_range
                }));
                assert!(without
                    .iter()
                    .any(|location| location.uri == *request_uri && location.range == use_range));

                let with = references_at(request_uri, request_source, use_start, true);
                assert_eq!(with.len(), expected_uses + 1);
                assert!(with.iter().any(|location| {
                    location.uri == provider_uri && location.range == declaration_range
                }));

                let from_declaration =
                    references_at(&provider_uri, provider, declaration_start, false);
                assert_eq!(from_declaration.len(), expected_uses);
                assert!(from_declaration.iter().all(|location| {
                    location.uri != provider_uri || location.range != declaration_range
                }));
            };

        let combine_declaration = provider.find("combine").expect("combine declaration");
        let combine_use = consumer.rfind("combine").expect("combine use");
        assert_declaration_policy(
            combine_declaration,
            combine_use,
            "combine",
            3,
            &consumer_uri,
            consumer,
        );

        let mk_declaration = provider.find("pub mk").expect("mk declaration") + "pub ".len();
        let mk_use = consumer.rfind("Wrap.mk").expect("mk use") + "Wrap.".len();
        assert_declaration_policy(mk_declaration, mk_use, "mk", 2, &consumer_uri, consumer);

        let mark_declaration = provider.find("Mark:").expect("nominal declaration");
        let mark_use = provider.rfind("Mark.mk").expect("nominal use");
        assert_declaration_policy(
            mark_declaration,
            mark_use,
            "Mark",
            2,
            &provider_uri,
            provider,
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_qualified_import_alias_references_use_the_exact_alias_token() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{Position, Range};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { as; first; second; }\n",
        )
        .expect("write package file");
        std::fs::write(
            dir.path().join("src/as.kio"),
            "mod as;\n\npub fn keep(value: .) -> . { value }\n",
        )
        .expect("write provider");
        let first = concat!(
            "mod first;\n",
            "\n",
            "import as as as;\n",
            "fn one() -> . { as.keep(()) }\n",
            "fn two() -> . { as.keep(()) }\n",
        );
        let first_path = dir.path().join("src/first.kio");
        std::fs::write(&first_path, first).expect("write first consumer");
        let second = concat!(
            "mod second;\n",
            "\n",
            "import as as model;\n",
            "fn unrelated() -> . { model.keep(()) }\n",
        );
        let second_path = dir.path().join("src/second.kio");
        std::fs::write(&second_path, second).expect("write second consumer");

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let first_path = std::fs::canonicalize(first_path).expect("canonical first consumer");
        let second_path = std::fs::canonicalize(second_path).expect("canonical second consumer");
        let first_uri =
            crate::lsp::diagnostics::path_to_uri(&first_path, dir.path()).expect("first URI");
        let second_uri =
            crate::lsp::diagnostics::path_to_uri(&second_path, dir.path()).expect("second URI");
        let line_index = LineIndex::new(first);
        let alias = "as";
        let alias_declaration =
            first.find("import as as as").expect("alias declaration") + "import as as ".len();
        let first_use = first.find("as.keep").expect("first alias use");
        let second_use = first.rfind("as.keep").expect("second alias use");
        let range_at = |start: usize| {
            let range = line_index.to_range(crate::span::Span::new(
                start as u32,
                (start + alias.len()) as u32,
            ));
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        let declaration_range = range_at(alias_declaration);
        let expected_uses = [range_at(first_use), range_at(second_use)];
        let references_at = |start: usize, include_declaration: bool| {
            let cursor = line_index.to_position(start as u32 + 1);
            crate::lsp::references::handle_references(
                &first_uri,
                &Position {
                    line: cursor.line,
                    character: cursor.character,
                },
                include_declaration,
                &analysis,
                None,
                dir.path(),
            )
            .expect("qualified import alias references")
        };

        for start in [alias_declaration, first_use] {
            let with_declaration = references_at(start, true);
            assert_eq!(with_declaration.len(), 3);
            assert!(
                with_declaration
                    .iter()
                    .all(|location| location.uri == first_uri)
            );
            assert_eq!(with_declaration[0].range, declaration_range);
            assert_eq!(with_declaration[1].range, expected_uses[0]);
            assert_eq!(with_declaration[2].range, expected_uses[1]);

            let without_declaration = references_at(start, false);
            assert_eq!(without_declaration.len(), 2);
            assert!(
                without_declaration
                    .iter()
                    .all(|location| location.uri == first_uri)
            );
            assert_eq!(without_declaration[0].range, expected_uses[0]);
            assert_eq!(without_declaration[1].range, expected_uses[1]);
        }

        let unrelated_alias = second.find("model.keep").expect("unrelated alias use");
        let unrelated_cursor = LineIndex::new(second).to_position(unrelated_alias as u32 + 1);
        let unrelated = crate::lsp::references::handle_references(
            &second_uri,
            &Position {
                line: unrelated_cursor.line,
                character: unrelated_cursor.character,
            },
            true,
            &analysis,
            None,
            dir.path(),
        )
        .expect("distinct alias has its own references");
        assert_eq!(unrelated.len(), 2);
        assert!(unrelated.iter().all(|location| location.uri == second_uri));

        let declaration_cursor = line_index.to_position(alias_declaration as u32 + 1);
        let declaration_position = Position {
            line: declaration_cursor.line,
            character: declaration_cursor.character,
        };
        assert!(
            crate::lsp::definition::handle_definition(
                &first_uri,
                &declaration_position,
                &analysis,
                None,
                dir.path(),
            )
            .is_none(),
            "qualified import aliases remain non-navigable by contract"
        );
        assert!(
            crate::lsp::rename::handle_prepare_rename(
                &first_uri,
                &declaration_position,
                &analysis,
                None,
            )
            .is_none(),
            "reference identity must not make qualified aliases renameable"
        );
        assert!(
            crate::lsp::rename::handle_rename(
                &first_uri,
                &declaration_position,
                "renamed",
                &analysis,
                None,
                dir.path(),
            )
            .is_err(),
            "qualified import aliases remain unsafe to rename"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_compact_nominal_members_have_exact_full_and_focused_definitions() {
        use crate::lsp::positions::LineIndex;
        use crate::pass::typecheck_full::ResolvedBinder;
        use lsp_types::{GotoDefinitionResponse, Position, Range};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { provider; consumer; }\n",
        )
        .expect("write package file");
        let provider = "mod provider;\n\npub type { Item: .; };\n";
        let provider_path = dir.path().join("src/provider.kio");
        std::fs::write(&provider_path, provider).expect("write provider");
        let consumer = concat!(
            "mod consumer;\n",
            "\n",
            "import provider as p;\n",
            "import provider {type Item}\n",
            "op + _ { impl p.Item.mk; };\n",
            "op - _ { impl Item.get; };\n",
        );
        let consumer_path = dir.path().join("src/consumer.kio");
        std::fs::write(&consumer_path, consumer).expect("write consumer");

        let full = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("full analysis succeeds");
        lsp_declaration_site_work_counters::reset();
        let focused = analyze_module_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
            &consumer_path,
        )
        .expect("focused consumer analysis succeeds");
        let focused_work = lsp_declaration_site_work_counters::snapshot();
        assert_eq!(focused_work.provider_tokenizations, 1);
        assert_eq!(focused_work.generated_label_map_builds, 1);

        let provider_path = std::fs::canonicalize(provider_path).expect("canonical provider");
        let consumer_path = std::fs::canonicalize(consumer_path).expect("canonical consumer");
        let provider_module = full
            .file_to_module
            .get(&provider_path)
            .expect("provider module");
        let consumer_module = full
            .file_to_module
            .get(&consumer_path)
            .expect("consumer module");
        assert_eq!(provider_module, "provider");
        assert_eq!(consumer_module, "consumer");
        assert!(
            focused
                .position_index
                .binders_iter()
                .all(|((module, _), _)| module == consumer_module)
        );

        let span = |start: usize, name: &str| {
            crate::span::Span::new(start as u32, (start + name.len()) as u32)
        };
        let nominal_start = provider.find("Item:").expect("nominal declaration");
        let nominal_span = span(nominal_start, "Item");
        let qualified_start = consumer.find("p.Item.mk").expect("qualified target");
        let qualified_spans = [
            (
                span(qualified_start, "p"),
                ResolvedBinder::QualifiedImport {
                    alias: "p".to_owned(),
                },
            ),
            (
                span(qualified_start + "p.".len(), "Item"),
                ResolvedBinder::Newtype {
                    module_path: "provider".to_owned(),
                    name: "Item".to_owned(),
                },
            ),
            (
                span(qualified_start + "p.Item.".len(), "mk"),
                ResolvedBinder::NewtypeMember {
                    module_path: "provider".to_owned(),
                    newtype: "Item".to_owned(),
                    member: "mk".to_owned(),
                },
            ),
        ];
        let selective_import_start = consumer
            .find("import provider {type Item}")
            .expect("selective import")
            + "import provider {type ".len();
        let selective_start = consumer.find("Item.get").expect("selective target");
        let selective_head = ResolvedBinder::Newtype {
            module_path: "provider".to_owned(),
            name: "Item".to_owned(),
        };
        let selective_member = ResolvedBinder::NewtypeMember {
            module_path: "provider".to_owned(),
            newtype: "Item".to_owned(),
            member: "get".to_owned(),
        };
        let selective_head_span = span(selective_start, "Item");
        let selective_member_span = span(selective_start + "Item.".len(), "get");
        let assert_binder =
            |analysis: &LspAnalysis, segment_span: crate::span::Span, expected: &ResolvedBinder| {
                let actual = analysis
                    .position_index
                    .binder_at(consumer_module, segment_span)
                    .unwrap_or_else(|| panic!("missing binder at {segment_span:?}"));
                assert_eq!(format!("{actual:?}"), format!("{expected:?}"));
            };

        for analysis in [&full, &focused] {
            for (segment_span, expected) in &qualified_spans {
                assert_binder(analysis, *segment_span, expected);
            }
            assert_binder(
                analysis,
                span(selective_import_start, "Item"),
                &selective_head,
            );
            assert_binder(analysis, selective_head_span, &selective_head);
            assert_binder(analysis, selective_member_span, &selective_member);
            for member in [&qualified_spans[2].1, &selective_member] {
                assert_eq!(
                    analysis.position_index.declaration_site(member),
                    Some((provider_module.as_str(), nominal_span)),
                    "generated members point to their source-written nominal declaration"
                );
            }
        }
        assert!(matches!(
            full.position_index.binder_at(provider_module, nominal_span),
            Some(ResolvedBinder::Newtype { module_path, name })
                if module_path == "provider" && name == "Item"
        ));

        let consumer_uri =
            crate::lsp::diagnostics::path_to_uri(&consumer_path, dir.path()).expect("consumer URI");
        let provider_uri =
            crate::lsp::diagnostics::path_to_uri(&provider_path, dir.path()).expect("provider URI");
        let consumer_lines = LineIndex::new(consumer);
        let provider_lines = LineIndex::new(provider);
        let expected = provider_lines.to_range(nominal_span);
        let expected = Range {
            start: Position {
                line: expected.start.line,
                character: expected.start.character,
            },
            end: Position {
                line: expected.end.line,
                character: expected.end.character,
            },
        };
        for analysis in [&full, &focused] {
            for member_start in [
                qualified_start + "p.Item.".len(),
                selective_start + "Item.".len(),
            ] {
                let cursor = consumer_lines.to_position(member_start as u32);
                let response = crate::lsp::definition::handle_definition(
                    &consumer_uri,
                    &Position {
                        line: cursor.line,
                        character: cursor.character,
                    },
                    analysis,
                    None,
                    dir.path(),
                )
                .expect("generated callable member resolves to its nominal declaration");
                let GotoDefinitionResponse::Scalar(location) = response else {
                    panic!("expected a scalar definition response")
                };
                assert_eq!(location.uri, provider_uri);
                assert_eq!(location.range, expected);
            }
        }

        for (member_start, member_name) in [
            (qualified_start + "p.Item.".len(), "mk"),
            (selective_start + "Item.".len(), "get"),
        ] {
            let cursor = consumer_lines.to_position(member_start as u32);
            let position = Position {
                line: cursor.line,
                character: cursor.character,
            };
            let member_span = span(member_start, member_name);
            let member_range = consumer_lines.to_range(member_span);
            let member_range = Range {
                start: Position {
                    line: member_range.start.line,
                    character: member_range.start.character,
                },
                end: Position {
                    line: member_range.end.line,
                    character: member_range.end.character,
                },
            };

            let full_with = crate::lsp::references::handle_references(
                &consumer_uri,
                &position,
                true,
                &full,
                None,
                dir.path(),
            )
            .expect("full generated-member references");
            assert_eq!(full_with.len(), 2);
            assert_eq!(full_with[0].uri, consumer_uri);
            assert_eq!(full_with[0].range, member_range);
            assert_eq!(full_with[1].uri, provider_uri);
            assert_eq!(full_with[1].range, expected);

            let full_without = crate::lsp::references::handle_references(
                &consumer_uri,
                &position,
                false,
                &full,
                None,
                dir.path(),
            )
            .expect("full generated-member uses");
            assert_eq!(full_without.len(), 1);
            assert_eq!(full_without[0].uri, consumer_uri);
            assert_eq!(full_without[0].range, member_range);

            let focused_with = crate::lsp::references::handle_references(
                &consumer_uri,
                &position,
                true,
                &focused,
                None,
                dir.path(),
            )
            .expect("focused generated-member references");
            assert_eq!(focused_with.len(), 1);
            assert_eq!(focused_with[0].uri, consumer_uri);
            assert_eq!(focused_with[0].range, member_range);
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_recursive_nominals_keep_exact_declarations_and_rename_identities() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{GotoDefinitionResponse, Position, Range};

        let source = concat!(
            "mod pkg/main;\n",
            "pub rec type { Item: Item; }\n",
            "pub rec type Tree = { Branch: Tree; };\n",
            "pub type { Named: . { pub mk; pub get; }; Other: .; }\n",
            "op + _ { impl Item.mk; };\n",
            "op - _ { impl Branch.mk; };\n",
            "op ! _ { impl Named.mk; };\n",
        );
        let (dir, analysis, source_path) = analyze_lsp_fixture(source);
        let uri =
            crate::lsp::diagnostics::path_to_uri(&source_path, dir.path()).expect("source URI");
        let lines = LineIndex::new(source);
        let position = |start: usize| {
            let point = lines.to_position(start as u32);
            Position {
                line: point.line,
                character: point.character,
            }
        };
        let range = |start: usize, name: &str| {
            let range = lines.to_range(crate::span::Span::new(
                start as u32,
                (start + name.len()) as u32,
            ));
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };

        for (name, target, occurrences, member_declaration) in [
            ("Item", "impl Item.mk", 3, None),
            ("Branch", "impl Branch.mk", 2, None),
            ("Named", "impl Named.mk", 2, Some("pub mk")),
        ] {
            let declaration = source
                .find(&format!("{name}:"))
                .expect("nominal declaration");
            let head = source.find(target).expect("nominal target") + "impl ".len();
            let member = head + name.len() + 1;
            let expected = GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: uri.clone(),
                range: range(declaration, name),
            });
            assert_eq!(
                crate::lsp::definition::handle_definition(
                    &uri,
                    &position(head),
                    &analysis,
                    None,
                    dir.path(),
                ),
                Some(expected.clone()),
                "nominal head must resolve to its recursive declaration"
            );
            assert_eq!(
                crate::lsp::definition::handle_definition(
                    &uri,
                    &position(member),
                    &analysis,
                    None,
                    dir.path(),
                ),
                Some(member_declaration.map_or(expected, |needle| {
                    GotoDefinitionResponse::Scalar(lsp_types::Location {
                        uri: uri.clone(),
                        range: range(source.find(needle).unwrap() + "pub ".len(), "mk"),
                    })
                })),
                "mk resolves to its written role or the owning nominal declaration"
            );
            let references = crate::lsp::references::handle_references(
                &uri,
                &position(head),
                true,
                &analysis,
                None,
                dir.path(),
            )
            .expect("nominal references");
            assert!(
                references
                    .iter()
                    .any(|location| location.range == range(declaration, name))
            );
            assert!(
                references
                    .iter()
                    .any(|location| location.range == range(head, name))
            );
            let highlights = crate::lsp::highlight::handle_document_highlight(
                &uri,
                &position(declaration),
                &analysis,
                None,
            )
            .expect("nominal declaration highlights");
            assert_eq!(
                highlights.len(),
                occurrences,
                "{name} declaration highlights"
            );
            assert!(
                crate::lsp::rename::handle_prepare_rename(&uri, &position(head), &analysis, None)
                    .is_some(),
                "ordinary nominal names prepare a rename"
            );
            let edit = crate::lsp::rename::handle_rename(
                &uri,
                &position(head),
                "Renamed",
                &analysis,
                None,
                dir.path(),
            )
            .expect("ordinary nominal rename succeeds")
            .expect("nominal rename edits");
            let edits = edit.changes.as_ref().unwrap().get(&uri).unwrap();
            assert_eq!(edits.len(), occurrences, "{name}");
            assert!(edits.iter().all(|edit| edit.new_text == "Renamed"));
            assert!(
                crate::lsp::rename::handle_prepare_rename(&uri, &position(member), &analysis, None)
                    .is_none(),
                "fixed mk member cannot be renamed"
            );
        }

        let tree_declaration =
            source.find("type Tree").expect("named compact alias") + "type ".len();
        let tree_use = source.find("Branch: Tree").expect("named alias use") + "Branch: ".len();
        assert_eq!(
            crate::lsp::definition::handle_definition(
                &uri,
                &position(tree_use),
                &analysis,
                None,
                dir.path(),
            ),
            Some(GotoDefinitionResponse::Scalar(lsp_types::Location {
                uri: uri.clone(),
                range: range(tree_declaration, "Tree"),
            }))
        );
        let edit = crate::lsp::rename::handle_rename(
            &uri,
            &position(tree_use),
            "Forest",
            &analysis,
            None,
            dir.path(),
        )
        .expect("named compact alias rename succeeds")
        .expect("named compact alias edits");
        let edits = edit
            .changes
            .as_ref()
            .expect("plain rename edits")
            .get(&uri)
            .expect("same-module Tree edits");
        assert_eq!(edits.len(), 2);
        assert!(edits.iter().all(|edit| edit.new_text == "Forest"));
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_references_use_exact_local_and_type_parameter_declarations() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{Position, Range};

        let source = concat!(
            "mod pkg/main;\n",
            "fn apply[A][*F](f: F[A], value: A) -> A { value }\n",
            "type { Pack[A] <E>: A & E { mk; get; }; };\n",
        );
        let (dir, analysis, source_path) = analyze_lsp_fixture(source);
        let uri =
            crate::lsp::diagnostics::path_to_uri(&source_path, dir.path()).expect("source URI");
        let line_index = LineIndex::new(source);
        let range = |start: usize, name: &str| {
            let range = line_index.to_range(crate::span::Span::new(
                start as u32,
                (start + name.len()) as u32,
            ));
            Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        let references_at = |start: usize, include_declaration: bool| {
            let cursor = line_index.to_position(start as u32);
            crate::lsp::references::handle_references(
                &uri,
                &Position {
                    line: cursor.line,
                    character: cursor.character,
                },
                include_declaration,
                &analysis,
                None,
                dir.path(),
            )
            .expect("binder references")
            .into_iter()
            .map(|location| location.range)
            .collect::<Vec<_>>()
        };

        let a_decl = source.find("[A]").expect("A declaration") + 1;
        let a_use = source.find("F[A]").expect("A use") + 2;
        let a_decl_range = range(a_decl, "A");
        assert!(references_at(a_decl, true).contains(&a_decl_range));
        let a_without_decl = references_at(a_decl, false);
        assert!(!a_without_decl.contains(&a_decl_range));
        assert!(a_without_decl.contains(&range(a_use, "A")));
        assert!(references_at(a_use, true).contains(&a_decl_range));
        let a_without_use_cursor = references_at(a_use, false);
        assert!(!a_without_use_cursor.contains(&a_decl_range));
        assert!(a_without_use_cursor.contains(&range(a_use, "A")));

        let f_decl = source.find("[*F]").expect("F declaration") + 2;
        let f_use = source.find("F[A]").expect("F use");
        let f_decl_range = range(f_decl, "F");
        assert!(references_at(f_decl, true).contains(&f_decl_range));
        assert!(!references_at(f_decl, false).contains(&f_decl_range));
        assert!(references_at(f_use, true).contains(&f_decl_range));
        let f_without_use_cursor = references_at(f_use, false);
        assert!(!f_without_use_cursor.contains(&f_decl_range));
        assert!(f_without_use_cursor.contains(&range(f_use, "F")));

        let e_decl = source.find("<E>").expect("E declaration") + 1;
        let e_use = source.find("A & E").expect("E use") + "A & ".len();
        let e_decl_range = range(e_decl, "E");
        assert!(references_at(e_decl, true).contains(&e_decl_range));
        assert!(!references_at(e_decl, false).contains(&e_decl_range));
        assert!(references_at(e_use, true).contains(&e_decl_range));
        let e_without_use_cursor = references_at(e_use, false);
        assert!(!e_without_use_cursor.contains(&e_decl_range));
        assert!(e_without_use_cursor.contains(&range(e_use, "E")));

        let value_decl = source.find("value: A").expect("value declaration");
        let value_use = source.rfind("value").expect("value use");
        let value_decl_range = range(value_decl, "value");
        assert!(references_at(value_decl, true).contains(&value_decl_range));
        let value_without_decl = references_at(value_decl, false);
        assert!(!value_without_decl.contains(&value_decl_range));
        assert!(value_without_decl.contains(&range(value_use, "value")));
        assert!(references_at(value_use, true).contains(&value_decl_range));
        let value_without_use_cursor = references_at(value_use, false);
        assert!(!value_without_use_cursor.contains(&value_decl_range));
        assert!(value_without_use_cursor.contains(&range(value_use, "value")));
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_rec_calls_keep_surface_member_identity_and_spans() {
        use crate::lsp::positions::LineIndex;
        use lsp_types::{HoverContents, PrepareRenameResponse, Range};

        let source = concat!(
            "mod pkg/main;\n",
            "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
            "rec(loop) {\n",
            "  fn first(value: .) -> . { recur second(value) };\n",
            "  fn second(value: .) -> . { recur first(value) }\n",
            "}\n",
        );
        let (dir, analysis, source_path) = analyze_lsp_fixture(source);
        let uri =
            crate::lsp::diagnostics::path_to_uri(&source_path, dir.path()).expect("source URI");
        let line_index = LineIndex::new(source);
        let call_start = source.find("recur second").expect("recursive call") + "recur ".len();
        let declaration_start = source.find("fn second").expect("member declaration") + "fn ".len();
        let call_span = crate::span::Span::new(call_start as u32, call_start as u32 + 6);
        let declaration_span =
            crate::span::Span::new(declaration_start as u32, declaration_start as u32 + 6);
        let cursor = line_index.to_position(call_span.start + 1);
        let position = lsp_types::Position {
            line: cursor.line,
            character: cursor.character,
        };
        let as_range = |span| {
            let range = line_index.to_range(span);
            Range {
                start: lsp_types::Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: lsp_types::Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };

        let hover = crate::lsp::hover::handle_hover(&uri, &position, &analysis, None)
            .expect("rec member hover");
        assert_eq!(hover.range, Some(as_range(call_span)));
        let HoverContents::Markup(markup) = hover.contents else {
            panic!("hover uses Markdown")
        };
        assert!(markup.value.contains(". -> ."), "{}", markup.value);
        assert!(!markup.value.contains("Rec_state"), "{}", markup.value);

        let references = crate::lsp::references::handle_references(
            &uri,
            &position,
            true,
            &analysis,
            None,
            dir.path(),
        )
        .expect("rec member references");
        let mut ranges = references
            .into_iter()
            .map(|location| location.range)
            .collect::<Vec<_>>();
        ranges.sort_by_key(|range| (range.start.line, range.start.character));
        assert_eq!(
            ranges,
            vec![as_range(call_span), as_range(declaration_span)]
        );

        let prepared = crate::lsp::rename::handle_prepare_rename(&uri, &position, &analysis, None)
            .expect("rec member prepareRename");
        let PrepareRenameResponse::RangeWithPlaceholder { range, placeholder } = prepared else {
            panic!("prepareRename returns a placeholder")
        };
        assert_eq!(range, as_range(call_span));
        assert_eq!(placeholder, "second");

        let edit = crate::lsp::rename::handle_rename(
            &uri,
            &position,
            "renamed",
            &analysis,
            None,
            dir.path(),
        )
        .expect("rename succeeds")
        .expect("rename produces edits");
        let edits = edit
            .changes
            .expect("plain workspace changes")
            .into_values()
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(edits.len(), 2);
        assert!(edits.iter().all(|edit| edit.new_text == "renamed"));
        assert!(edits.iter().any(|edit| edit.range == as_range(call_span)));
        assert!(
            edits
                .iter()
                .any(|edit| edit.range == as_range(declaration_span))
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn recursive_rename_checks_capture_in_every_member() {
        use lsp_types::Position;
        let source = concat!(
            "mod pkg/main;\n",
            "host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
            "rec(drive) {\n",
            "  pub fn one[A](x: A) -> A { x };\n",
            "  fn two[A](_f: [B] A -> B, value: A) -> A { value };\n",
            "}\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, dir.path()).unwrap();
        let rename = |pos, name| {
            crate::lsp::rename::handle_rename(&uri, &pos, name, &analysis, None, dir.path())
        };
        let error = rename(Position::new(3, 13), "B").unwrap_err();
        assert!(error.contains("conflict"), "{error}");
        let local = rename(Position::new(4, 17), "C").unwrap().unwrap();
        let mut positions = local.changes.unwrap()[&uri]
            .iter()
            .map(|edit| edit.range.start)
            .collect::<Vec<_>>();
        positions.sort();
        assert_eq!(positions, [Position::new(4, 17), Position::new(4, 25)]);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_recursive_type_parameters_belong_to_their_own_member() {
        use crate::lsp::positions::LineIndex;
        let source = concat!(
            "mod pkg/main;\n",
            "host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
            "rec(drive) {\n",
            "  pub fn one[A](x: A) -> A { recur two((), x) };\n",
            "  fn two[A](_u: ., value: A) -> A { let v = value; v };\n",
            "}\n",
            "rec(drive) fn cont[A](x: A) -> A { let .(yp: A) = recur(cont) cont(x); yp }\n",
            "pub fn use_cont() { cont(()) }\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, dir.path()).unwrap();
        let index = LineIndex::new(source);
        for (line, text) in source.lines().enumerate() {
            for name in ["A", "yp"] {
                let sites = text
                    .match_indices(name)
                    .map(|(column, _)| lsp_types::Position::new(line as u32, column as u32))
                    .collect::<Vec<_>>();
                for site in &sites {
                    let mut refs = crate::lsp::references::handle_references(
                        &uri,
                        site,
                        true,
                        &analysis,
                        None,
                        dir.path(),
                    )
                    .expect("references for this member")
                    .into_iter()
                    .map(|loc| loc.range.start)
                    .collect::<Vec<_>>();
                    refs.sort();
                    assert_eq!(refs, sites, "{text} at {site:?}");
                }
            }
        }
        let group = source
            .lines()
            .enumerate()
            .skip(3)
            .take(2)
            .flat_map(|(line, text)| {
                text.match_indices('A')
                    .map(move |(col, _)| lsp_types::Position::new(line as u32, col as u32))
            })
            .collect::<Vec<_>>();
        assert_eq!(group.len(), 6);
        for site in &group {
            let rename =
                crate::lsp::rename::handle_rename(&uri, site, "B", &analysis, None, dir.path())
                    .unwrap()
                    .unwrap();
            assert_eq!(rename.changes.as_ref().unwrap().len(), 1);
            let mut edits = rename.changes.unwrap()[&uri]
                .iter()
                .map(|edit| {
                    assert_eq!(edit.new_text, "B");
                    assert_eq!(edit.range.end.character, edit.range.start.character + 1);
                    edit.range.start
                })
                .collect::<Vec<_>>();
            edits.sort();
            assert_eq!(edits, group, "rename at {site:?}");
        }
        for part in ["let .(yp", "yp: A", "A) = recur", "yp }"] {
            let pos = index.to_position(source.find(part).unwrap() as u32);
            let pos = lsp_types::Position::new(pos.line, pos.character);
            let hover = crate::lsp::hover::handle_hover(&uri, &pos, &analysis, None).unwrap();
            let lsp_types::HoverContents::Markup(text) = hover.contents else {
                panic!()
            };
            assert_eq!(text.value, "```kio\nA\n```", "{part}");
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn only_unannotated_let_names_get_type_hints() {
        let source = concat!(
            "mod pkg/main;\n",
            "host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
            "pub fn nested[A](x: A) -> A { let .((y, _z), _t) = ((x,x),x); y }\n",
            "pub fn mixed[A](x: A) -> A { let .(yes, _no: A, _hole: _) = (x,x,x); yes }\n",
            "pub fn params[A]((x: A, z: A)) -> A { z }\n",
            "pub fn whole[A](whole: (x: A, w: A)) -> A { w }\n",
            "pub fn plain[A](x: A) -> A { let .(a: A) = x; let b = a; b }\n",
            "pub rec(drive) fn qux[A](x: A) -> A { let .(r, _v: A) = (recur(cont) qux(x),x); r }\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let focused = analyze_module_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
            &path,
        )
        .expect("focused analysis succeeds");
        for snapshot in [&analysis, &focused] {
            let mut names = snapshot
                .position_index
                .inlay_let_types_iter()
                .filter(|((m, _), _)| m == "pkg/main")
                .map(|((m, span), ty)| {
                    let name = &source[span.start as usize..span.end as usize];
                    let displayed = snapshot.position_index.display_let_type(m, *span, ty);
                    assert_eq!(
                        crate::pass::typecheck_core::display_type(&displayed),
                        "A",
                        "{name}"
                    );
                    name
                })
                .collect::<Vec<_>>();
            names.sort();
            assert_eq!(names, ["_t", "_z", "b", "r", "y", "yes"]);
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn sequence_let_hints_refer_to_written_names() {
        let (_dir, analysis, _) = analyze_lsp_fixture(COPIED_RECEIVER_SOURCE);
        let mut names = analysis
            .position_index
            .inlay_let_types_iter()
            .filter(|((m, _), _)| m == "pkg/main")
            .map(|((m, span), ty)| {
                let name = &COPIED_RECEIVER_SOURCE[span.start as usize..span.end as usize];
                let displayed = analysis.position_index.display_let_type(m, *span, ty);
                assert_eq!(
                    crate::pass::typecheck_core::display_type(&displayed),
                    if name == "first_value" {
                        "A"
                    } else {
                        "pkg.main.Right"
                    },
                    "{name}"
                );
                name
            })
            .collect::<Vec<_>>();
        names.sort();
        assert_eq!(names, ["first_value", "second_value"]);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn existential_let_payload_has_a_hint() {
        let source = concat!(
            "mod pkg/main; import __intrinsics__;\n",
            "type { Pack <U>: U & . { pub mk; pub get; }; };\n",
            "fn unpack(p: Pack) -> . { let .(<U> pair) = Pack.get(p); __snd__[U][.](pair) }\n",
        );
        let (_dir, analysis, _) = analyze_lsp_fixture(source);
        let names = analysis
            .position_index
            .inlay_let_types_iter()
            .map(|((m, span), ty)| {
                let name = &source[span.start as usize..span.end as usize];
                let displayed = analysis.position_index.display_let_type(m, *span, ty);
                assert_eq!(
                    crate::pass::typecheck_core::display_type(&displayed),
                    "U & .",
                    "{name}"
                );
                name
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["pair"]);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn pattern_projections_have_no_call_inlay() {
        let source = concat!(
            "mod pkg/main;\n",
            "host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
            "fn plain[A](x: A) -> A { let .(y, _z) = (x, x); y }\n",
            "rec(drive) fn qux[A](x: A) -> A { let .(y, _z) = (recur(cont) qux(x), x); y }\n",
            "pub fn demo() { plain(qux(())) }\n",
        );
        let (_dir, analysis, _) = analyze_lsp_fixture(source);
        let mut actual = analysis
            .position_index
            .display_call_type_arguments("pkg/main")
            .into_iter()
            .map(|(span, _)| span.start as usize)
            .collect::<Vec<_>>();
        actual.sort();
        assert_eq!(
            actual,
            [
                source.find("plain(qux").unwrap() + 5,
                source.find("qux(())").unwrap() + 3
            ]
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_recursive_views_keep_source_results_and_only_authored_inlays() {
        use crate::lsp::{hover::handle_hover, positions::LineIndex};
        let source = concat!(
            "mod pkg/main;\n",
            "host fn drive[S][R](step: S -> (S | R), state: S) -> R;\n",
            "rec(drive) {\n",
            "  pub fn one[A](x: A) -> A { recur two((), x) };\n",
            "  fn two[A](_u: ., value: A) -> A { let v = value; v };\n",
            "}\n",
            "rec(drive) fn cont[A](x: A) -> A { let y = recur(cont) cont(x); y }\n",
            "pub rec(drive) fn other[A](arg: A) -> A { let y = recur(cont) other(arg); y }\n",
            "pub fn use_cont() { other(cont(())) }\n",
        );
        let (dir, analysis, path) = analyze_lsp_fixture(source);
        let uri = crate::lsp::diagnostics::path_to_uri(&path, dir.path()).unwrap();
        let index = LineIndex::new(source);
        let hover = |part: &str| {
            let pos = index.to_position(source.find(part).unwrap() as u32);
            let pos = lsp_types::Position::new(pos.line, pos.character);
            handle_hover(&uri, &pos, &analysis, None).map(|h| {
                let lsp_types::HoverContents::Markup(text) = h.contents else {
                    panic!()
                };
                text.value
            })
        };
        use crate::pass::typecheck_full::ResolvedBinder;
        for member in ["cont[A]", "other[A]"] {
            let start = source.find(member).unwrap();
            let binding = start + source[start..].find("y =").unwrap();
            let reference = start + source[start..].find("y }").unwrap();
            let token = |i: usize| crate::span::Span::new(i as u32, i as u32 + 1);
            assert_eq!(
                analysis
                    .position_index
                    .binder_at("pkg/main", token(reference)),
                Some(&ResolvedBinder::Local {
                    name: "y".into(),
                    decl_span: Some(token(binding))
                })
            );
        }
        for part in [
            "x: A) -> A { let y",
            "arg: A) -> A { let y",
            "arg); y",
            "recur two",
            "recur(cont)",
            "let v",
            "value;",
            "x); y",
            "y }",
        ] {
            assert_eq!(hover(part).as_deref(), Some("```kio\nA\n```"), "{part}");
        }
        let mut lets = analysis
            .position_index
            .inlay_let_types_iter()
            .filter(|((m, _), _)| m == "pkg/main")
            .map(|((_, span), _)| &source[span.start as usize..span.end as usize])
            .collect::<Vec<_>>();
        lets.sort();
        assert_eq!(lets, ["v", "y", "y"]);
        let args = analysis
            .position_index
            .display_call_type_arguments("pkg/main");
        assert_eq!(args.len(), 2, "{args:?}");
        assert!(
            args.iter()
                .any(|(span, _)| span.start as usize == source.find("cont(())").unwrap() + 4)
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_rec_call_inside_operator_operand_keeps_surface_member_position() {
        use crate::pass::typecheck_full::ResolvedBinder;

        let source = concat!(
            "mod pkg/main;\n",
            "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
            "fn choose(left: ., right: .) -> . { left }\n",
            "op _ + _ { impl choose; };\n",
            "rec(loop) {\n",
            "  fn first(value: .) -> . { recur(cont) second(value) + value };\n",
            "  fn second(value: .) -> . { recur first(value) }\n",
            "}\n",
        );
        let (_, analysis, _) = analyze_lsp_fixture(source);
        let call_start = source
            .find("recur(cont) second")
            .expect("mode-qualified recursive call")
            + "recur(cont) ".len();
        let call_span = crate::span::Span::new(call_start as u32, call_start as u32 + 6);

        assert!(
            analysis
                .position_index
                .type_at("pkg/main", call_span)
                .is_some(),
            "recursive call in operator operand has no recorded type"
        );
        assert!(matches!(
            analysis.position_index.binder_at("pkg/main", call_span),
            Some(ResolvedBinder::Fn { module_path, name })
                if module_path == "pkg/main" && name == "second"
        ));
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_analysis_keeps_complete_overlay_paths_without_disk_files() {
        let root = PathBuf::from("/kio-wasm/demo");
        let mut files = BTreeMap::new();
        files.insert(
            root.join("demo.pkg.kio"),
            "pkg demo;\n\nbridge { main; }\n".to_owned(),
        );
        files.insert(
            root.join("src/main.kio"),
            "mod main;\n\npub fn run() -> . { () }\n".to_owned(),
        );
        let overlay = package_collection::SourceOverlay::complete(root.clone(), files);

        let analysis =
            analyze_workspace_at_with_overlay_lsp(&root, &overlay).expect("analysis succeeds");

        assert_eq!(
            analysis.file_to_module.get(&root.join("src/main.kio")),
            Some(&"main".to_owned())
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_analysis_indexes_selective_nominal_import_identity() {
        use crate::lsp::positions::LineIndex;
        use crate::pass::typecheck_full::ResolvedBinder;
        use lsp_types::Position;

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { origin; consumer; }\n",
        )
        .expect("write package file");
        let origin = "mod origin;\n\npub type { Item: .; };\n";
        let origin_file = dir.path().join("src/origin.kio");
        std::fs::write(&origin_file, origin).expect("write origin");
        let consumer = concat!(
            "mod consumer;\n\n",
            "import origin {type Item}\n\n",
            "pub fn make() -> Item { Item.mk(()) }\n",
            "pub fn unwrap(value: Item) -> . { Item.get(value) }\n",
        );
        std::fs::write(dir.path().join("src/consumer.kio"), consumer).expect("write consumer");

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let import_start = consumer.find("Item}").expect("nominal import");
        let import_span = crate::span::Span::new(import_start as u32, import_start as u32 + 4);
        assert!(
            analysis
                .position_index
                .binders_iter()
                .any(|((module, span), binder)| {
                    module == "consumer"
                        && *span == import_span
                        && matches!(
                            binder,
                            ResolvedBinder::Newtype { module_path, name }
                                if module_path == "origin" && name == "Item"
                        )
                })
        );
        let use_start = consumer.find("Item.mk").expect("nominal use");
        let use_span = crate::span::Span::new(use_start as u32, use_start as u32 + 4);
        assert!(
            analysis
                .position_index
                .binders_iter()
                .any(|((module, span), binder)| {
                    module == "consumer"
                        && *span == use_span
                        && matches!(
                            binder,
                            ResolvedBinder::Newtype { module_path, name }
                                if module_path == "origin" && name == "Item"
                        )
                }),
            "ordinary nominal uses keep the selected provider identity"
        );
        let consumer_file = std::fs::canonicalize(dir.path().join("src/consumer.kio"))
            .expect("canonical consumer path");
        let origin_file = std::fs::canonicalize(origin_file).expect("canonical origin path");
        let consumer_uri =
            crate::lsp::diagnostics::path_to_uri(&consumer_file, dir.path()).expect("consumer URI");
        let origin_uri =
            crate::lsp::diagnostics::path_to_uri(&origin_file, dir.path()).expect("origin URI");
        let line_index = LineIndex::new(consumer);
        let (description, offset) = (
            "fixed nominal member",
            consumer.find("Item.get").expect("projector member") + "Item.".len(),
        );
        let cursor = line_index.to_position(offset as u32);
        let position = Position {
            line: cursor.line,
            character: cursor.character,
        };
        assert!(
            crate::lsp::rename::handle_prepare_rename(&consumer_uri, &position, &analysis, None,)
                .is_none(),
            "{description} must not prepare an incomplete rename"
        );
        assert!(
            crate::lsp::rename::handle_rename(
                &consumer_uri,
                &position,
                "Renamed",
                &analysis,
                None,
                dir.path(),
            )
            .is_err(),
            "{description} must refuse a rename of a fixed member role"
        );

        let origin_lines = LineIndex::new(origin);
        let declaration_start = origin.find("Item:").expect("provider nominal declaration");
        let declaration_cursor = origin_lines.to_position(declaration_start as u32);
        let declaration_position = Position {
            line: declaration_cursor.line,
            character: declaration_cursor.character,
        };
        let references = crate::lsp::references::handle_references(
            &origin_uri,
            &declaration_position,
            false,
            &analysis,
            None,
            dir.path(),
        )
        .expect("provider nominal references");
        let consumer_ranges = references
            .iter()
            .filter(|location| location.uri == consumer_uri)
            .map(|location| location.range)
            .collect::<Vec<_>>();
        let consumer_range = |span| {
            let range = line_index.to_range(span);
            lsp_types::Range {
                start: Position {
                    line: range.start.line,
                    character: range.start.character,
                },
                end: Position {
                    line: range.end.line,
                    character: range.end.character,
                },
            }
        };
        assert!(
            consumer_ranges.contains(&consumer_range(import_span)),
            "a provider declaration query must include the selective nominal import"
        );
        assert!(
            consumer_ranges.contains(&consumer_range(use_span)),
            "a provider declaration query must include the consumer nominal use"
        );
        assert!(
            references.iter().all(|location| location.uri != origin_uri),
            "includeDeclaration=false must omit the provider nominal declaration"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_nominal_member_preserves_comment_separated_qualification() {
        use crate::pass::typecheck_full::ResolvedBinder;

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { imported; qualified; consumer; }\n",
        )
        .expect("write package file");
        std::fs::write(
            dir.path().join("src/imported.kio"),
            "mod imported;\n\npub type { Item: .; };\n",
        )
        .expect("write imported provider");
        std::fs::write(
            dir.path().join("src/qualified.kio"),
            "mod qualified;\n\npub type { Item: .; };\n",
        )
        .expect("write qualified provider");
        let consumer = concat!(
            "mod consumer;\n",
            "\n",
            "import imported {type Item}\n",
            "import qualified as item;\n",
            "\n",
            "pub fn make() -> item.Item { item. // keep qualification through trivia\n",
            "Item.mk(()) }\n",
        );
        std::fs::write(dir.path().join("src/consumer.kio"), consumer).expect("write consumer");

        let parsed_consumer = crate::pass::parser::parse(consumer).expect("parse consumer");
        let qualified_leaf = consumer.rfind("mk(").expect("qualified nominal member") as u32;
        let classified = crate::tokens::dump_with_module(consumer, &parsed_consumer)
            .expect("classify consumer")
            .into_iter()
            .find(|token| token.span.start == qualified_leaf)
            .expect("qualified member token");
        assert!(
            matches!(
                classified.kind,
                crate::tokens::TokenKind::EntityNameFunctionReference
            ),
            "parsed member role was lost: {:?}",
            classified.kind
        );

        let analysis = analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        )
        .expect("analysis succeeds");
        let use_start = consumer.rfind("mk(").expect("qualified nominal member");
        let use_span = crate::span::Span::new(use_start as u32, use_start as u32 + 2);
        let binders_at_use: Vec<_> = analysis
            .position_index
            .binders_iter()
            .filter(|((module, span), _)| module == "consumer" && *span == use_span)
            .map(|(_, binder)| format!("{binder:?}"))
            .collect();
        assert!(
            analysis
                .position_index
                .binders_iter()
                .any(|((module, span), binder)| {
                    module == "consumer"
                        && *span == use_span
                        && matches!(
                            binder,
                            ResolvedBinder::NewtypeMember { module_path, newtype, member }
                                if module_path == "qualified" && newtype == "Item" && member == "mk"
                        )
                }),
            "the parsed qualified path must not be rebound to imported.Item: {binders_at_use:?}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_unused_warning_uses_decl_span_for_shadowed_lets() {
        let source = concat!(
            "mod pkg/main;\n",
            "\n",
            "pub fn run() -> . {\n",
            "  let x = ();\n",
            "  let x = ();\n",
            "  x\n",
            "}\n",
        );
        let analysis = analyze_lsp_source(source);
        assert_eq!(analysis.warnings.len(), 1, "{:?}", analysis.warnings);
        let outer_x = source.find("let x").expect("outer let") + "let ".len();
        let warning = &analysis.warnings[0];
        assert_eq!(
            warning.span,
            crate::span::Span::new(outer_x as u32, outer_x as u32 + 1)
        );
        assert_eq!(warning.message, "unused binding `x`");
        assert_eq!(warning.fixes.len(), 2);
        assert_eq!(warning.fixes[0].edits[0].span, warning.span);
        assert_eq!(warning.fixes[0].edits[0].replacement, "_x");
        assert_eq!(
            warning.fixes[1].applicability,
            crate::error::Applicability::MaybeIncorrect
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_unused_parameter_warning_has_only_prefix_fix() {
        let source = concat!(
            "mod pkg/main;\n",
            "\n",
            "pub fn run(x: .) -> . {\n",
            "  ()\n",
            "}\n",
        );
        let analysis = analyze_lsp_source(source);
        assert_eq!(analysis.warnings.len(), 1, "{:?}", analysis.warnings);
        let x = source.find("x: .").expect("parameter x");
        let warning = &analysis.warnings[0];
        assert_eq!(warning.span, crate::span::Span::new(x as u32, x as u32 + 1));
        assert_eq!(warning.message, "unused binding `x`");
        assert_eq!(warning.fixes.len(), 1);
        assert_eq!(warning.fixes[0].edits[0].replacement, "_x");
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn unused_binding_fix_preserves_existing_underscore_references() {
        let source = "mod pkg/main;
pub fn keep[A](kept: A, ignored: A) -> A {
    let _value = kept;
    let value = ignored;
    _value
}
pub fn other(value: .) { () }";
        let analysis = analyze_lsp_source(source);
        let edits: Vec<_> = analysis
            .warnings
            .iter()
            .map(|w| &w.fixes[0].edits[0])
            .collect();
        assert_eq!(edits.len(), 2);
        assert_eq!(edits[0].replacement, "_value_");
        assert_eq!(edits[1].replacement, "_value");
        let mut edited = source.to_owned();
        for edit in edits.into_iter().rev() {
            edited.replace_range(
                edit.span.start as usize..edit.span.end as usize,
                &edit.replacement,
            );
        }
        assert!(analyze_lsp_source(&edited).warnings.is_empty());
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_unused_parameter_warning_covers_rec_group_member() {
        let source = concat!(
            "mod pkg/main;\n",
            "\n",
            "host fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
            "\n",
            "rec(loop) pub fn run(x: .) -> . {\n",
            "  ()\n",
            "}\n",
        );
        let analysis = analyze_lsp_source(source);
        assert_eq!(analysis.warnings.len(), 1, "{:?}", analysis.warnings);
        let x = source.find("x: .").expect("parameter x");
        let warning = &analysis.warnings[0];
        assert_eq!(warning.span, crate::span::Span::new(x as u32, x as u32 + 1));
        assert_eq!(warning.message, "unused binding `x`");
        assert_eq!(warning.fixes.len(), 1);
        assert_eq!(warning.fixes[0].edits[0].replacement, "_x");
    }

    fn stage_error(package: &str, path: &str, span: crate::span::Span) -> PackageStageResult<()> {
        PackageStageResult {
            key: key(package),
            result: Err(vec![LocatedError {
                file_path: PathBuf::from(path),
                error: Error::type_(span, package),
            }]),
        }
    }

    #[test]
    fn package_stage_errors_keep_all_ordered_by_package_path_then_span() {
        let results = vec![
            stage_error("z", "/z/main.kio", crate::span::Span::new(1, 2)),
            stage_error("a", "/a/z.kio", crate::span::Span::new(1, 2)),
            stage_error("a", "/a/a.kio", crate::span::Span::new(5, 6)),
            stage_error("a", "/a/a.kio", crate::span::Span::new(3, 4)),
        ];

        let errors = package_stage_errors(&results);

        assert_eq!(errors.len(), 4);
        assert_eq!(errors[0].file_path, PathBuf::from("/a/a.kio"));
        assert_eq!(errors[0].error.diag().0, crate::span::Span::new(3, 4));
        assert_eq!(errors[1].file_path, PathBuf::from("/a/a.kio"));
        assert_eq!(errors[1].error.diag().0, crate::span::Span::new(5, 6));
    }

    #[test]
    fn analysis_failure_keeps_only_earliest_exit_category() {
        let errors = vec![
            LocatedError {
                file_path: PathBuf::from("/pkg/type.kio"),
                error: Error::type_(crate::span::Span::new(1, 2), "type"),
            },
            LocatedError {
                file_path: PathBuf::from("/pkg/use.kio"),
                error: Error::import(crate::span::Span::new(3, 4), "use"),
            },
            LocatedError {
                file_path: PathBuf::from("/pkg/type2.kio"),
                error: Error::type_(crate::span::Span::new(5, 6), "type2"),
            },
        ];

        let failure = AnalysisFailure::from_errors(errors, HashMap::new());

        assert_eq!(failure.errors.len(), 1);
        assert_eq!(failure.errors[0].file_path, PathBuf::from("/pkg/use.kio"));
    }

    #[cfg(feature = "surface")]
    #[test]
    fn resolution_error_skips_unused_code_analysis() {
        let root = tempfile::tempdir().expect("temporary package");
        std::fs::create_dir_all(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("app.pkg.kio"), "pkg app; bridge { main }")
            .expect("write package");
        for (body, expected_error, expected_walks) in
            [("()", None, 1), ("missing()", Some(ExitCode::NameRes), 0)]
        {
            std::fs::write(
                root.path().join("src/main.kio"),
                format!("mod main; pub fn run() -> . {{ {body} }}"),
            )
            .expect("write module");
            let workspace = package_collection::walk(root.path()).expect("parse package");
            let before = crate::unused_code::MODULE_WARNING_WALKS.get();
            let result = prepare_resolved_package_from_walked::<FullPipeline>(
                &workspace,
                SourceWarningSelection::ALL,
            );
            assert_eq!(result.err(), expected_error);
            assert_eq!(
                crate::unused_code::MODULE_WARNING_WALKS.get() - before,
                expected_walks
            );
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn suppressing_all_source_warnings_skips_the_module_walk() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("app.pkg.kio"), "pkg app; bridge { main }").unwrap();
        std::fs::write(
            root.path().join("src/main.kio"),
            "mod main; pub fn run(unused: .) -> . { () }",
        )
        .unwrap();
        let workspace = package_collection::walk(root.path()).unwrap();
        for (selection, expected) in [
            (SourceWarningSelection::NONE, 0),
            (SourceWarningSelection::ALL, 1),
        ] {
            let before = crate::unused_code::MODULE_WARNING_WALKS.get();
            let result =
                prepare_resolved_package_from_walked::<FullPipeline>(&workspace, selection)
                    .unwrap();
            assert_eq!(
                crate::unused_code::MODULE_WARNING_WALKS.get() - before,
                expected
            );
            assert_eq!(result.warnings.len(), expected);
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn analysis_collects_independent_fn_body_errors_in_one_module() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create module dir");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { main; }\n",
        )
        .expect("write package file");
        std::fs::write(
            dir.path().join("src/main.kio"),
            "mod main;\n\npub fn a() -> . { 1 }\n\npub fn b() -> . { 2 }\n",
        )
        .expect("write module");

        let failure = match analyze_workspace_at(dir.path(), false) {
            Ok(_) => panic!("analysis should fail"),
            Err(failure) => failure,
        };

        assert_eq!(failure.errors.len(), 2);
        assert!(
            failure
                .errors
                .iter()
                .all(|error| error.error.exit_code() == ExitCode::Type)
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_analysis_collects_independent_fn_body_errors_in_one_module() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create module dir");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { main; }\n",
        )
        .expect("write package file");
        std::fs::write(
            dir.path().join("src/main.kio"),
            "mod main;\n\npub fn a() -> . { 1 }\n\npub fn b() -> . { 2 }\n",
        )
        .expect("write module");

        let failure = match analyze_workspace_at_with_overlay_lsp(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
        ) {
            Ok(_) => panic!("analysis should fail"),
            Err(failure) => failure,
        };

        assert_eq!(failure.errors.len(), 2);
        assert!(
            failure
                .errors
                .iter()
                .all(|error| error.error.exit_code() == ExitCode::Type)
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    fn write_lsp_user_macro_package(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir.join("src/pkg")).expect("create module dir");
        std::fs::write(
            dir.join("pkg.pkg.kio"),
            "pkg pkg;

bridge { main; bad; macros; }
",
        )
        .expect("write package file");
        std::fs::write(
            dir.join("src/macros.kio"),
            "mod macros;

import __comptime__;

pub pure fn id_impl(ct: __Comptime__, _source: __Type__, value: __Checked_term__, _target: __Type__) -> __Checked_term__ {
value
}

pub pure fn fail_impl(ct: __Comptime__, _source: __Type__, _value: __Checked_term__, _target: .) -> __Checked_term__ {
__macro_error__(ct, __\"bad macro ran\"__(ct))
}

pub macro id_user : [Source] Source -> [Target] Target { impl id_impl; };

pub macro fail_user : [Source] Source -> [Target] Target { impl fail_impl; };
",
        )
        .expect("write macro package");
        let main_path = dir.join("src/main.kio");
        std::fs::write(
            &main_path,
            "mod main;

import macros {macro id_user}

pub fn run() -> . { id_user[.](()) }
",
        )
        .expect("write main");
        std::fs::write(
            dir.join("src/bad.kio"),
            "mod bad;

import macros {macro fail_user}

pub fn bad() -> . { fail_user[.](()) }
",
        )
        .expect("write bad");
        main_path
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_focused_analysis_does_not_evaluate_sibling_user_macro() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main_path = write_lsp_user_macro_package(dir.path());
        let overlay = package_collection::SourceOverlay::empty();
        let cancel = crate::lsp::cancel::CancellationToken::new();

        let focused = analyze_module_at_with_overlay_lsp_cancellable(
            dir.path(),
            &overlay,
            &main_path,
            &cancel,
        )
        .expect("focused analysis should not be cancelled");
        assert!(
            focused.is_ok(),
            "focused analysis should not force the bad sibling macro: {focused:?}"
        );

        let full = analyze_workspace_at_with_overlay_lsp(dir.path(), &overlay)
            .expect_err("full analysis should evaluate the bad sibling macro");
        assert!(
            full.errors.iter().any(|error| {
                let (_, message) = error.error.diag();
                message.contains("bad macro ran")
            }),
            "full analysis should expose the sibling macro failure: {full:?}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    fn collect_test_forces<T: Send, E: Send>(
        targets: &[PackageModuleKey],
        force: impl Fn(&PackageModuleKey) -> Result<T, E> + Send + Sync,
    ) -> Vec<Result<T, E>> {
        let cancel = crate::lsp::cancel::CancellationToken::new();
        #[cfg(not(feature = "parallel"))]
        let results = collect_cancellable_focused_forces(targets, &cancel, force);
        #[cfg(feature = "parallel")]
        let results = {
            use std::sync::{Mutex, mpsc};
            let (entered, first) = mpsc::channel();
            let (ready, last) = mpsc::channel();
            let first = Mutex::new(first);
            let last = Mutex::new(last);
            let timeout = std::time::Duration::from_secs(10);

            // The first force remains active until the last force has a result.
            // The second handshake proves overlap even if the last worker starts first.
            rayon::ThreadPoolBuilder::new()
                .num_threads(2)
                .build()
                .expect("build focused-force test pool")
                .install(|| {
                    collect_cancellable_focused_forces(targets, &cancel, |target| {
                        if target == &targets[0] {
                            entered.send(()).unwrap();
                            last.lock()
                                .unwrap()
                                .recv_timeout(timeout)
                                .expect("last force did not overlap the first");
                        }
                        if Some(target) == targets.last() {
                            first
                                .lock()
                                .unwrap()
                                .recv_timeout(timeout)
                                .expect("first force did not start");
                            let result = force(target);
                            ready.send(()).unwrap();
                            return result;
                        }
                        force(target)
                    })
                })
        };
        results.expect("uncancelled collection should complete")
    }

    #[cfg(all(feature = "surface", feature = "lsp", feature = "parallel"))]
    #[test]
    fn focused_force_collection_overlaps_work_and_preserves_input_order() {
        let targets = ["a", "b", "c", "d"].map(PackageModuleKey::new);
        let results = collect_test_forces(&targets, |target| {
            Ok::<_, &'static str>(target.as_str().to_owned())
        });

        assert_eq!(
            results.into_iter().collect::<Result<Vec<_>, _>>(),
            Ok(vec![
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "d".to_owned()
            ]),
            "completion order must not change deterministic collection order"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn focused_force_collection_cancels_before_queued_work() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let targets: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .map(PackageModuleKey::new)
            .collect();
        let cancel = crate::lsp::cancel::CancellationToken::new();
        let calls = AtomicUsize::new(0);
        let run = || {
            collect_cancellable_focused_forces(&targets, &cancel, |_| {
                calls.fetch_add(1, Ordering::SeqCst);
                cancel.cancel();
                Ok::<_, &'static str>(())
            })
        };
        #[cfg(feature = "parallel")]
        let result = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("build single-thread cancellation pool")
            .install(run);
        #[cfg(not(feature = "parallel"))]
        let result = run();

        assert!(result.is_none(), "cancelled work must not be published");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "cancellation should prevent queued module work from starting"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn focused_force_collection_keeps_first_error_in_input_order() {
        let targets = ["a", "b", "c"].map(PackageModuleKey::new);
        let results = collect_test_forces(&targets, |target| match target.as_str() {
            "a" => Err("first"),
            "c" => Err("second"),
            _ => Ok(()),
        });

        assert_eq!(
            results.into_iter().find_map(Result::err),
            Some("first"),
            "worker completion order must not change the serial first error"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_focused_force_reports_the_same_first_module_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src/pkg")).expect("create module dir");
        std::fs::write(
            dir.path().join("pkg.pkg.kio"),
            "pkg pkg;\n\nbridge { main; alpha; beta; }\n",
        )
        .expect("write package file");
        std::fs::write(
            dir.path().join("src/alpha.kio"),
            "mod alpha;\n\npub fn alpha_value() -> . { missing_alpha }\n",
        )
        .expect("write alpha module");
        std::fs::write(
            dir.path().join("src/beta.kio"),
            "mod beta;\n\npub fn beta_value() -> . { missing_beta }\n",
        )
        .expect("write beta module");
        let main_path = dir.path().join("src/main.kio");
        std::fs::write(
            &main_path,
            "mod main;

import beta {fn beta_value}

import alpha {fn alpha_value}

pub fn run() -> . { alpha_value() }
",
        )
        .expect("write main module");

        let failure = analyze_module_at_with_overlay_lsp_cancellable(
            dir.path(),
            &package_collection::SourceOverlay::empty(),
            &main_path,
            &crate::lsp::cancel::CancellationToken::new(),
        )
        .expect("focused analysis should not be cancelled")
        .expect_err("both imported module bodies should fail resolution");

        assert_eq!(failure.errors.len(), 1);
        let first = failure.primary_error();
        let canonical_root = dir.path().canonicalize().expect("canonical fixture root");
        assert_eq!(first.file_path, canonical_root.join("src/alpha.kio"));
        let (_, message) = first.error.diag();
        assert!(
            message.contains("missing_alpha"),
            "lexically first module error should remain primary: {message}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_repeated_alpha_equal_macro_callers_keep_written_names() {
        for reverse in [false, true] {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::create_dir_all(dir.path().join("src")).unwrap();
            std::fs::write(dir.path().join("pkg.pkg.kio"), "pkg pkg;\n").expect("write package");
            std::fs::write(
                dir.path().join("src/macros.kio"),
                "mod macros; import __comptime__;
pure fn keep(_ct: __Comptime__, _type: __Type__, value: __Checked_term__) -> __Checked_term__ { value }
pub macro echo : [T] T -> T { impl keep; };
",
            )
            .expect("write macro");
            let mut source = String::from("mod main; import macros {macro echo}\n");
            for number in 0..8 {
                source.push_str(&format!(
                    "fn make{number}[Name{number}](value: Name{number}) -> [Name{number}] Name{number} -> Name{number} {{ .[Item](x: Item) -> Item {{ x }} }}\n"
                ));
            }
            let mut names = vec![0, 1, 0, 2, 3, 4, 5, 6, 7, 0];
            if reverse {
                names.reverse();
            }
            source.push_str("pub fn run() -> . {\n");
            for (index, number) in names.iter().enumerate() {
                source.push_str(&format!("let result{index} = echo(make{number}(()));\n"));
            }
            source.push_str("() }\n");
            let main_path = dir.path().join("src/main.kio");
            std::fs::write(&main_path, &source).expect("write main");
            let overlay = package_collection::SourceOverlay::empty();
            let cancel = crate::lsp::cancel::CancellationToken::new();
            let memos = LspUserMacroMemos::default();
            let started = std::time::Instant::now();
            for _ in 0..3 {
                let analysis = analyze_module_at_with_overlay_lsp_cancellable_with_memos(
                    dir.path(),
                    &overlay,
                    &main_path,
                    &cancel,
                    &memos,
                )
                .expect("analysis is not cancelled")
                .expect("alpha-equivalent callers check");
                let index = &analysis.position_index;
                let mut observed = 0;
                for ((module, span), ty) in index.inlay_let_types_iter() {
                    if module != "main" {
                        continue;
                    }
                    let written = &source[span.start as usize..span.end as usize];
                    let position = written.strip_prefix("result").expect("let binding");
                    let number = names[position.parse::<usize>().expect("binding index")];
                    let projected = index.display_let_type(module, *span, ty);
                    assert_eq!(
                        crate::pass::typecheck_core::display_type(&projected),
                        format!("[Name{number}] Name{number} -> Name{number}")
                    );
                    observed += 1;
                }
                assert_eq!(observed, names.len());
            }
            let snapshot = memos
                .revisions
                .only_memo()
                .expect("one revision")
                .snapshot();
            assert_eq!(snapshot.user_macro.first_writes, 1);
            assert!(snapshot.user_macro.misses >= 8);
            assert!(snapshot.user_macro.hits > 0);
            eprintln!(
                "written binder memo: reverse={reverse} callers={} analyses=3 elapsed={:?} stats={:?}",
                names.len(),
                started.elapsed(),
                snapshot.user_macro
            );
        }
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_user_macro_memo_survives_repeated_same_snapshot_analysis() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main_path = write_lsp_user_macro_package(dir.path());
        let overlay = package_collection::SourceOverlay::empty();
        let cancel = crate::lsp::cancel::CancellationToken::new();
        let memos = LspUserMacroMemos::default();

        for _ in 0..2 {
            let result = analyze_module_at_with_overlay_lsp_cancellable_with_memos(
                dir.path(),
                &overlay,
                &main_path,
                &cancel,
                &memos,
            )
            .expect("focused analysis should not be cancelled");
            assert!(
                result.is_ok(),
                "focused analysis should succeed: {result:?}"
            );
        }

        let snapshot = memos
            .revisions
            .only_memo()
            .expect("expected one package memo entry")
            .snapshot();
        assert_eq!(
            snapshot.user_macro.misses, 1,
            "first focused request should compute the user-macro template once"
        );
        assert_eq!(
            snapshot.user_macro.hits, 1,
            "second identical focused request should reuse the user-macro template memo"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_missing_focus_fallback_reuses_worker_memos() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_lsp_user_macro_package(dir.path());
        std::fs::write(
            dir.path().join("src/bad.kio"),
            "mod bad;\n\npub fn bad() -> . { () }\n",
        )
        .expect("replace failing sibling");
        let missing_focus = dir.path().join("src/missing.kio");
        let overlay = package_collection::SourceOverlay::empty();
        let cancel = crate::lsp::cancel::CancellationToken::new();
        let memos = LspUserMacroMemos::default();

        for _ in 0..2 {
            let result = analyze_module_at_with_overlay_lsp_cancellable_with_memos(
                dir.path(),
                &overlay,
                &missing_focus,
                &cancel,
                &memos,
            )
            .expect("fallback analysis should not be cancelled");
            assert!(
                result.is_ok(),
                "fallback analysis should succeed: {result:?}"
            );
        }

        let snapshot = memos
            .revisions
            .only_memo()
            .expect("fallback should populate the worker's package memo")
            .snapshot();
        assert_eq!(snapshot.user_macro.misses, 1);
        assert_eq!(snapshot.user_macro.hits, 1);
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_user_macro_memo_invalidates_after_provider_edit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main_path = write_lsp_user_macro_package(dir.path());
        let overlay = package_collection::SourceOverlay::empty();
        let cancel = crate::lsp::cancel::CancellationToken::new();
        let memos = LspUserMacroMemos::default();

        let first = analyze_module_at_with_overlay_lsp_cancellable_with_memos(
            dir.path(),
            &overlay,
            &main_path,
            &cancel,
            &memos,
        )
        .expect("focused analysis should not be cancelled");
        assert!(first.is_ok(), "baseline analysis should succeed: {first:?}");

        let provider_path = dir.path().join("src/macros.kio");
        let provider = std::fs::read_to_string(&provider_path).expect("read macro provider");
        let edited = provider.replace(
            "\nvalue\n",
            "\n__macro_error__(ct, __\"edited macro ran\"__(ct))\n",
        );
        assert_ne!(
            edited, provider,
            "provider edit should replace the branch body"
        );
        std::fs::write(provider_path, edited).expect("edit macro provider");

        let second = analyze_module_at_with_overlay_lsp_cancellable_with_memos(
            dir.path(),
            &overlay,
            &main_path,
            &cancel,
            &memos,
        )
        .expect("focused analysis should not be cancelled")
        .expect_err("edited macro should reject the call");
        assert!(
            second.errors.iter().any(|error| {
                let (_, message) = error.error.diag();
                message.contains("edited macro ran")
            }),
            "the edited provider, not the cached baseline, must be evaluated: {second:?}"
        );
    }

    #[cfg(all(feature = "surface", feature = "lsp"))]
    #[test]
    fn lsp_user_macro_fingerprint_ignores_unrelated_package_source() {
        fn key(name: &str) -> PackageKey {
            PackageKey {
                canonical_dir: PathBuf::from(name),
                package_name: name.to_owned(),
            }
        }

        fn package(path: &str, source: &str) -> package_collection::ParsedPackage {
            package_collection::ParsedPackage {
                root_dir: PathBuf::from(path),
                modules: Vec::new(),
                lazy_modules: BTreeMap::new(),
                package_file: None,
                dep_files: Vec::new(),
                sources: BTreeMap::from([(PathBuf::from(path), source.to_owned())]),
            }
        }

        let a = key("a");
        let b = key("b");
        let baseline = package_collection::ParsedPackageCollection {
            root: a.clone(),
            packages: BTreeMap::from([
                (a.clone(), package("a/main.kio", "mod a/main;\n")),
                (b.clone(), package("b/main.kio", "mod b/main;\n")),
            ]),
        };
        let edited_b = package_collection::ParsedPackageCollection {
            root: a.clone(),
            packages: BTreeMap::from([
                (a.clone(), package("a/main.kio", "mod a/main;\n")),
                (
                    b.clone(),
                    package("b/main.kio", "mod b/main;\n\nfn x() -> . { () }\n"),
                ),
            ]),
        };

        let baseline_fingerprints = lsp_user_macro_package_fingerprints(&baseline);
        let edited_fingerprints = lsp_user_macro_package_fingerprints(&edited_b);

        assert_eq!(baseline_fingerprints.get(&a), edited_fingerprints.get(&a));
        assert_ne!(baseline_fingerprints.get(&b), edited_fingerprints.get(&b));
    }
}

/// Generic check pipeline. The driver glue (cwd walk, parse, package
/// assembly, resolve, cycle check, in-body resolution, typer call)
/// is uniform; the [`Pipeline`] trait controls the lowering pass and
/// the typer entry point.
pub fn compile_package_with<P: Pipeline>()
-> Result<crate::prime::typer::ValidatedPrimePackage, ExitCode>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    // `skip_ok = false`: a fully typed root package is the contract.
    compile_workspace_with::<P>(false).map(|w| {
        w.root_package.expect(
            "compile_package_with passes skip_ok = false, so the root is always typechecked",
        )
    })
}

/// PackageCollection-aware compile pipeline. Walks `cwd`, parses each local
/// package source file, runs it through the [`Pipeline`] impl,
/// validates bridge admission, then typechecks each package.
///
/// `kio check` runs this with `skip_ok = true` and discards
/// everything past the root; `kio build` runs it with
/// `skip_ok = false` and emits each package.
///
/// When `skip_ok` is set, Phase 4 consults each package's
/// package-check cache: a package whose whole-source content
/// hash is unchanged skips re-typechecking entirely (it produces no
/// `Package<Prime>` — fine, the `kio check` caller discards the
/// workspace). Caches are (re)written after a green typecheck for
/// every non-skipped package.
pub fn compile_workspace_with<P: Pipeline>(
    skip_ok: bool,
) -> Result<TypedPackageCollection, ExitCode>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return Err(ExitCode::Internal);
        }
    };
    compile_workspace_with_at::<P>(&cwd, skip_ok)
}

/// As [`compile_workspace_with`], but takes the workspace root
/// directory as an explicit argument. See [`compile_workspace_at`]
/// for the motivating use case.
///
/// Wraps [`analyze_workspace_with_at`] (which returns the structured
/// [`AnalysisFailure`] in-process callers consume) with the CLI's
/// print-and-return-exit-code shape.
pub fn compile_workspace_with_at<P: Pipeline>(
    root: &Path,
    skip_ok: bool,
) -> Result<TypedPackageCollection, ExitCode>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    analyze_workspace_with_at::<P>(root, skip_ok, &package_collection::SourceOverlay::empty())
        .inspect(|typed| {
            typed
                .operational_warnings
                .emit_cache_diagnostics(&WarningPolicy::default())
        })
        .map_err(|fail| report_analysis_failure(&fail))
}

/// As [`compile_workspace_with_at`], but renders the failure diagnostic
/// into `buf` rather than printing to stderr (`cmd::package_fanout`).
pub fn compile_workspace_with_at_buffered<P: Pipeline>(
    root: &Path,
    skip_ok: bool,
    buf: &mut String,
) -> Result<TypedPackageCollection, ExitCode>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    let typed =
        analyze_workspace_with_at::<P>(root, skip_ok, &package_collection::SourceOverlay::empty())
            .map_err(|fail| render_analysis_failure(&fail, buf))?;
    typed
        .operational_warnings
        .write_cache_diagnostics(buf, &WarningPolicy::default());
    Ok(typed)
}

/// In-process variant of [`compile_workspace_with_at`]: same pipeline
/// (parse → lower → resolve → typecheck), but failures return a
/// structured [`AnalysisFailure`] instead of printing the diagnostic
/// to stderr. The [`crate::lsp`] server consumes this to surface
/// type-error squiggles through `publishDiagnostics`.
///
/// `overlay` redirects per-file reads to in-memory text the caller
/// holds. Non-LSP callers pass `&SourceOverlay::empty()` so every read
/// falls through to disk; the LSP server populates the overlay with
/// the editor's buffer for every open URI before calling.
pub fn analyze_workspace_with_at<P: Pipeline>(
    root: &Path,
    skip_ok: bool,
    overlay: &package_collection::SourceOverlay,
) -> Result<TypedPackageCollection, AnalysisFailure>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    let (parsed_ws, workspace_walk_elapsed) = walk_timed_workspace(root, overlay, None)?;
    analyze_parsed_workspace_with::<P>(
        &parsed_ws,
        skip_ok,
        workspace_walk_elapsed,
        crate::cache::policy::caches_enabled(),
        SourceWarningSelection::ALL,
        None,
    )
}

fn walk_timed_workspace(
    root: &Path,
    overlay: &package_collection::SourceOverlay,
    request: Option<&super::linger::Request>,
) -> Result<(package_collection::ParsedPackageCollection, Duration), AnalysisFailure> {
    // Phase 1: collect and parse every local package source file.
    let log_frontend_timing = frontend_timing_log_enabled();
    let workspace_walk_start = log_frontend_timing.then(Instant::now);
    let parsed_ws = match package_collection::walk_inputs(root, overlay, request) {
        Ok(w) => w,
        Err((walk_err, partial_sources)) => {
            return Err(AnalysisFailure::from_walk_error(walk_err, partial_sources));
        }
    };
    let workspace_walk_elapsed = workspace_walk_start
        .map(|start| start.elapsed())
        .unwrap_or(Duration::ZERO);
    Ok((parsed_ws, workspace_walk_elapsed))
}

/// Analyze a workspace that has already been walked and parsed — the
/// post-walk half of [`analyze_workspace_with_at`] (lower → resolve →
/// bridge-admit → typecheck, with the package-check cache). `kio test`
/// walks once to census `equiv` blocks, then hands the same parsed
/// workspace here for the no-equiv fast path so the walk is not
/// repeated. `walk_elapsed` is threaded through only for the frontend
/// timing probe.
pub(crate) fn analyze_parsed_workspace_with<P: Pipeline>(
    parsed_ws: &package_collection::ParsedPackageCollection,
    skip_ok: bool,
    walk_elapsed: Duration,
    caches_enabled: bool,
    selection: SourceWarningSelection,
    timings: Option<&Recorder>,
) -> Result<TypedPackageCollection, AnalysisFailure>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    P::LoweredPhase: serde::Serialize + serde::de::DeserializeOwned,
    Module<P::LoweredPhase>: Send,
    PackageEntry<P::LoweredPhase>: Send + Sync,
    Package<P::LoweredPhase>: Sync,
    PackageCollection<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
    <crate::ast::Prime as crate::ast::Phase>::FnPurity:
        crate::ast::PhaseBridge<<P::LoweredPhase as crate::ast::Phase>::FnPurity>,
{
    let log_frontend_timing = frontend_timing_log_enabled();
    // Collect a global source map for diagnostic rendering.
    let source_map_start = log_frontend_timing.then(Instant::now);
    let mut sources: HashMap<PathBuf, String> = HashMap::new();
    for pkg in parsed_ws.packages.values() {
        for (k, v) in &pkg.sources {
            sources.insert(k.clone(), v.clone());
        }
        if let Some(recorder) = timings {
            recorder.access(|data| {
                for (file, _) in &pkg.modules {
                    data.modules.insert(file.clone(), ModuleTiming::Pending);
                }
            });
        }
    }
    let source_map_elapsed = source_map_start
        .map(|start| start.elapsed())
        .unwrap_or(Duration::ZERO);

    // Phase 1d: package-check cache. Compute each cache-enabled package's
    // whole-source hash once. When `skip_ok`, a package is
    // skip-eligible iff one on-disk entry validates against that
    // fingerprint and carries the lowered package-file summary.
    let package_cache_state_start = log_frontend_timing.then(Instant::now);
    let cache_state =
        PackageCheckCacheState::compute_with_policy(parsed_ws, P::CACHE_TAG, caches_enabled);
    let package_cache_state_elapsed = package_cache_state_start
        .map(|start| start.elapsed())
        .unwrap_or(Duration::ZERO);
    let typed_cache_state = std::sync::OnceLock::new();

    // Phase 2–5: lower, resolve, validate bridge admission, and
    // typecheck each local package entry.
    let log_status = std::env::var("KIO_DEBUG_PACKAGE_CHECK_CACHE")
        .map(|v| v == "1")
        .unwrap_or(false);
    let root_key = parsed_ws.root.clone();
    let mut typed_by_package: BTreeMap<PackageKey, crate::prime::typer::ValidatedPrimePackage> =
        BTreeMap::new();
    let mut package_check_skipped: BTreeSet<PackageKey> = BTreeSet::new();
    let package_keys: Vec<PackageKey> = parsed_ws.packages.keys().cloned().collect();
    let package_results: Vec<PackageStageResult<PackagePipelineOutcome<P::LoweredPhase>>> =
        crate::maybe_par_iter!(&package_keys)
            .map(|key| {
                let parsed_pkg = parsed_ws
                    .packages
                    .get(key)
                    .expect("package key came from ParsedPackageCollection::packages");
                let result: Result<PackagePipelineOutcome<P::LoweredPhase>, Vec<LocatedError>> =
                    (|| {
                        let package_check_lookup_start = Instant::now();
                        let package_cache = cache_state.cache(key);
                        let package_check_hit = if caches_enabled {
                            cache_state.load_entry::<P::LoweredPhase>(
                                &package_cache,
                                key,
                                selection,
                            )
                        } else {
                            None
                        };
                        let package_check_skipped = skip_ok && package_check_hit.is_some();
                        if let Some(recorder) = timings {
                            recorder.phase(
                                "Package cache lookup",
                                package_check_lookup_start.elapsed(),
                            );
                        }
                        if package_check_skipped {
                            if let Some(recorder) = timings {
                                recorder.access(|data| {
                                    for (file, _) in &parsed_pkg.modules {
                                        data.modules.insert(
                                            file.clone(),
                                            ModuleTiming::Reused {
                                                reason: "package cache",
                                                finished: None,
                                            },
                                        );
                                    }
                                });
                            }
                            if log_frontend_timing {
                                log_frontend_timing_line(
                                    key,
                                    FrontendTiming {
                                        prepare: Duration::ZERO,
                                        forced_modules: 0,
                                        typed_hits: 0,
                                        typed_misses: 0,
                                        package_check_lookup: package_check_lookup_start.elapsed(),
                                        typed_cache_lookup: Duration::ZERO,
                                        typed_cache_store: Duration::ZERO,
                                        lower_resolve: Duration::ZERO,
                                        pipeline_typecheck: Duration::ZERO,
                                        prime_validation: Duration::ZERO,
                                        prime_stages: Default::default(),
                                        package_check_skipped: true,
                                        import_body_type: Duration::ZERO,
                                        summary_levels: 0,
                                        summary_max_width: 0,
                                        user_macro_timing: Default::default(),
                                    },
                                );
                            }
                            return Ok(PackagePipelineOutcome {
                                warnings: package_check_hit
                                    .expect("checked package cache hit")
                                    .warnings,
                                manifest_summary: None,
                                typechecked: PackageTypecheckOutcome::Skipped,
                            });
                        }
                        let cached_warnings = package_check_hit.map(|entry| entry.warnings);
                        let requested = if cached_warnings.is_some() {
                            SourceWarningSelection::NONE
                        } else {
                            selection
                        };
                        let reuse_validation = skip_ok
                            && cached_warnings.is_none()
                            && requested != SourceWarningSelection::NONE
                            && cache_state.has_validated_partial::<P::LoweredPhase>(
                                &package_cache,
                                key,
                                requested,
                            );
                        let package_check_lookup = package_check_lookup_start.elapsed();
                        let (typed_cache_state, _) = typed_cache_state.get_or_init(|| {
                            let start = log_frontend_timing.then(Instant::now);
                            let state = TypedCacheState::compute_with_policy(
                                parsed_ws,
                                P::CACHE_TAG,
                                caches_enabled,
                            );
                            (state, start.map(|t| t.elapsed()).unwrap_or_default())
                        });
                        let summary_start = Instant::now();
                        let prepared = build_package_summary::<P>(
                            key,
                            parsed_pkg,
                            typed_cache_state,
                            timings,
                            requested != SourceWarningSelection::NONE,
                        );
                        let summary_elapsed = summary_start.elapsed();
                        if let Some(recorder) = timings {
                            recorder
                                .phase("Lowering, resolution and cache lookup", summary_elapsed);
                        }
                        let (lowering_context, summary) = prepared.map_err(one_stage_error)?;
                        let typed_hit_count = summary.typed_hit_count;
                        let typed_miss_count = summary.typed_miss_count;
                        let typed_cache_lookup = summary.typed_cache_lookup;
                        let summary_levels = summary.schedule.levels.len();
                        let summary_max_width = summary
                            .schedule
                            .levels
                            .iter()
                            .map(Vec::len)
                            .max()
                            .unwrap_or(0);
                        let pipeline_typecheck_start = Instant::now();
                        let checked = typecheck_package_with_summary_scheduler::<P>(
                            key,
                            parsed_pkg,
                            &lowering_context,
                            summary,
                            typed_cache_state,
                            requested,
                            reuse_validation,
                        );
                        let pipeline_typecheck = pipeline_typecheck_start.elapsed();
                        if let Some(recorder) = timings {
                            recorder.phase("Module checks and cache writes", pipeline_typecheck);
                        }
                        let checked = checked?;
                        let mut prime_stages = Default::default();
                        let (typechecked, prime_validation) = match checked.package {
                            Some(package) => {
                                let start = Instant::now();
                                let validated =
                                    crate::prime::typer::check_normalized_package_with_timing(
                                        package,
                                        log_frontend_timing.then_some(&mut prime_stages),
                                    );
                                let elapsed = start.elapsed();
                                if let Some(recorder) = timings {
                                    recorder.phase("Kio′ validation", elapsed);
                                }
                                (
                                    PackageTypecheckOutcome::Checked(Box::new(
                                        validated.map_err(one_stage_error)?,
                                    )),
                                    elapsed,
                                )
                            }
                            None => (PackageTypecheckOutcome::RefreshedWarnings, Duration::ZERO),
                        };
                        if log_frontend_timing {
                            log_frontend_timing_line(
                                key,
                                FrontendTiming {
                                    prepare: summary_elapsed,
                                    forced_modules: checked.forced_modules,
                                    typed_hits: typed_hit_count,
                                    typed_misses: typed_miss_count,
                                    package_check_lookup,
                                    typed_cache_lookup,
                                    typed_cache_store: checked.typed_cache_store,
                                    lower_resolve: Duration::ZERO,
                                    pipeline_typecheck,
                                    prime_validation,
                                    prime_stages,
                                    package_check_skipped,
                                    import_body_type: Duration::ZERO,
                                    summary_levels,
                                    summary_max_width,
                                    user_macro_timing: checked.user_macro_timing,
                                },
                            );
                        }
                        Ok(PackagePipelineOutcome {
                            warnings: cached_warnings.unwrap_or(checked.warnings),
                            manifest_summary: Some(checked.manifest_summary),
                            typechecked,
                        })
                    })();
                PackageStageResult {
                    key: key.clone(),
                    result,
                }
            })
            .collect();
    if log_frontend_timing {
        log_frontend_workspace_timing_line(
            &parsed_ws.root,
            FrontendWorkspaceTiming {
                walk: walk_elapsed,
                source_map: source_map_elapsed,
                package_cache_state: package_cache_state_elapsed,
                typed_cache_state: typed_cache_state
                    .get()
                    .map_or(Duration::ZERO, |(_, elapsed)| *elapsed),
                packages: parsed_ws.packages.len(),
            },
        );
    }
    let errors = package_stage_errors(&package_results);
    if !errors.is_empty() {
        return Err(AnalysisFailure::from_errors(errors, sources));
    }
    let mut warnings_by_package = BTreeMap::new();
    let mut manifest_summaries = BTreeMap::new();
    for result in package_results {
        let outcome = result
            .result
            .expect("package pipeline errors returned before workspace insertion");
        warnings_by_package.insert(result.key.clone(), outcome.warnings);
        match outcome.typechecked {
            PackageTypecheckOutcome::Skipped => {
                package_check_skipped.insert(result.key.clone());
                if log_status {
                    eprintln!(
                        "package-check-cache hit: {} (typecheck skipped)",
                        result.key.package_name
                    );
                }
            }
            PackageTypecheckOutcome::RefreshedWarnings => {
                if log_status {
                    eprintln!(
                        "package-check-cache refreshed warnings: {} (validation reused)",
                        result.key.package_name
                    );
                }
                manifest_summaries.insert(result.key, outcome.manifest_summary);
            }
            PackageTypecheckOutcome::Checked(package) => {
                typed_by_package.insert(result.key.clone(), *package);
                manifest_summaries.insert(result.key, outcome.manifest_summary);
            }
        }
    }

    // Phase 4b: write each non-skipped package's package-check
    // cache. The whole workspace typechecked green above (any
    // failure returned early), so every cache file written here
    // reflects a known-good public surface — partial caches never
    // land. Skipped packages already have a valid on-disk cache,
    // so they're left alone. `KIO_DEBUG_PACKAGE_CHECK_CACHE=1` logs
    // each write's hit / miss / first-write status.
    //
    // Gated on [`cache::policy::caches_enabled`]: when the operator
    // hasn't opted in to the Kio-semantic caches, the write loop
    // is skipped entirely so the cache stays cold (no stale entries
    // accumulate on disk between development edits).
    let mut operational_warnings = super::compilation_warnings::OperationalWarnings::default();
    if caches_enabled {
        let package_cache_store_keys: Vec<PackageKey> =
            parsed_ws.packages.keys().cloned().collect();
        let mut package_cache_store_results: Vec<_> =
            crate::maybe_par_iter!(&package_cache_store_keys)
                .filter(|key| !package_check_skipped.contains(*key))
                .filter_map(|key| {
                    let summary = manifest_summaries.get(key)?.as_ref()?;
                    let cache = cache_state.cache(key);
                    if !cache.is_enabled() {
                        return None;
                    }
                    let cache_key = cache_state.cache_key(key, selection);
                    let status = log_status.then(|| match cache.entry_path(&cache_key) {
                        Some(path) if path.exists() => "miss (re-checked)",
                        _ => "first-write",
                    });
                    let entry = cache_state.entry_for::<P::LoweredPhase>(
                        key,
                        summary.package.package_file().cloned(),
                        warnings_by_package[key].clone(),
                    );
                    let store_start = Instant::now();
                    let store_result = cache.store(&cache_key, &entry);
                    let duration = store_start.elapsed();
                    if let Some(recorder) = timings {
                        recorder.phase("Package cache write", duration);
                    }
                    let warning = store_result.err().map(|e| {
                        let path = cache
                            .entry_path(&cache_key)
                            .map(|p| DisplayPath(&p).to_string())
                            .unwrap_or_else(|| "<disabled>".to_owned());
                        format!("could not write package-check cache `{path}`: {e}")
                    });
                    Some(PackageCheckStoreResult {
                        key: key.clone(),
                        status,
                        duration,
                        warning,
                    })
                })
                .collect();
        package_cache_store_results.sort_by(|a, b| a.key.cmp(&b.key));
        for result in package_cache_store_results {
            if let Some(status) = result.status {
                eprintln!("package-check-cache {status}: {}", result.key.package_name);
            }
            if log_frontend_timing {
                log_frontend_package_store_timing_line(&result.key, result.duration);
            }
            if let Some(message) = result.warning {
                operational_warnings.cache_write.push(
                    super::compilation_warnings::CacheWriteWarning {
                        package: result.key.package_name,
                        message,
                    },
                );
            }
        }
    }

    // Phase 6: hand the typed collection over to the caller. When
    // `skip_ok` skipped the root, `root_package` is `None` — the
    // `kio check` caller discards the collection, so that's fine;
    // `kio build` never skips, so it always sees `Some`.
    let root_package = typed_by_package.remove(&root_key);
    Ok(TypedPackageCollection {
        warnings: warnings_by_package
            .remove(&root_key)
            .expect("checked root package"),
        operational_warnings,
        root_key,
        root_package,
    })
}

/// Per-run package-check-cache state: each cache-enabled package's current
/// whole-source content hash, computed once from the parsed workspace. Drives
/// both package-skip decisions and the cache writes after a green workspace
/// check.
struct PackageCheckCacheState {
    /// Each cache-enabled package's current whole-source content hash. Moves on
    /// any source edit — `pub` or not, signature or body.
    source_hashes: BTreeMap<PackageKey, SourceHash>,
    /// Active semantic cache roots. Missing entries are disabled.
    cache_roots: crate::cache::roots::SemanticCacheRoots,
    /// Pipeline-specific infix for the cache filename
    /// ([`Pipeline::CACHE_TAG`]) — keeps the `kio` and
    /// `kio-prime` binaries from sharing a cache file.
    cache_tag: PipelineTag,
}

struct TypedCacheState {
    cache_roots: crate::cache::roots::SemanticCacheRoots,
    debug_shared_root: Option<PathBuf>,
    module_deps: BTreeMap<(PackageKey, PackageModuleKey), Vec<TypedModuleDependency>>,
    cache_tag: PipelineTag,
}

impl TypedCacheState {
    #[cfg(feature = "surface")]
    fn disabled(cache_tag: &'static str) -> Self {
        Self {
            cache_roots: crate::cache::roots::SemanticCacheRoots::empty(),
            debug_shared_root: None,
            module_deps: BTreeMap::new(),
            cache_tag: PipelineTag::new(cache_tag),
        }
    }

    fn compute_with_policy(
        parsed_ws: &package_collection::ParsedPackageCollection,
        cache_tag: &'static str,
        caches_enabled: bool,
    ) -> Self {
        let cache_tag = PipelineTag::new(cache_tag);
        if !caches_enabled {
            return Self {
                cache_roots: crate::cache::roots::SemanticCacheRoots::empty(),
                debug_shared_root: None,
                module_deps: BTreeMap::new(),
                cache_tag,
            };
        }
        let cache_roots = crate::cache::roots::SemanticCacheRoots::compute(parsed_ws);
        let debug_shared_root = std::env::var_os("KIO_DEBUG_TYPED_CACHE_ROOT")
            .filter(|root| !root.is_empty())
            .map(PathBuf::from)
            .filter(|root| root.is_absolute());
        let mut module_deps = BTreeMap::new();
        // Package name, build configuration, and bridge globs do not enter a
        // regular module's lowering or typing environment. The current package
        // boundary is rebuilt and validated in `build_package_summary` before
        // any typed-module lookup, so only module-typing dependencies belong in
        // this semantic key.
        for (key, parsed_pkg) in &parsed_ws.packages {
            if cache_roots.root_for(key).is_none() {
                continue;
            }
            let same_package_surfaces = same_package_public_surfaces(parsed_pkg);
            let same_package_macro_impls = same_package_macro_impl_surfaces(parsed_pkg);
            let same_package_known_modules: BTreeSet<PackageModuleKey> =
                same_package_surfaces.keys().cloned().collect();
            let same_package_macro_known_modules: BTreeSet<PackageModuleKey> =
                same_package_macro_impls.keys().cloned().collect();
            let package_name = parsed_pkg
                .package_file
                .as_ref()
                .map(|e| PackageName::new(e.package_name.clone()));
            for (_, module) in &parsed_pkg.modules {
                let module_path = package_storage_module_path(module, package_name.as_ref());
                let mut deps = Vec::new();
                collect_same_package_import_fingerprints(
                    module,
                    package_name.as_ref(),
                    &same_package_surfaces,
                    &same_package_macro_impls,
                    &same_package_known_modules,
                    &same_package_macro_known_modules,
                    &mut deps,
                );
                deps.sort_by_key(TypedModuleDependency::label);
                module_deps.insert((key.clone(), module_path), deps);
            }
        }

        Self {
            cache_roots,
            debug_shared_root,
            module_deps,
            cache_tag,
        }
    }

    fn cache_for(&self, key: &PackageKey) -> crate::cache::typed::TypedModuleCache {
        if !crate::cache::policy::caches_enabled() {
            return crate::cache::typed::TypedModuleCache::disabled();
        }
        let Some(package_root) = self.cache_roots.root_for(key) else {
            return crate::cache::typed::TypedModuleCache::disabled();
        };
        let root = self.debug_shared_root.as_deref().unwrap_or(package_root);
        crate::cache::typed::TypedModuleCache::open(root.to_path_buf())
            .unwrap_or_else(|_| crate::cache::typed::TypedModuleCache::disabled())
    }

    fn key_for_active_cache(
        &self,
        cache: &crate::cache::typed::TypedModuleCache,
        package_key: &PackageKey,
        parsed_pkg: &ParsedPackage,
        module_path: &PackageModuleKey,
        file_path: &Path,
    ) -> Option<crate::cache::typed::TypedModuleCacheKey> {
        if !cache.is_enabled() {
            return None;
        }
        #[cfg(test)]
        typed_cache_work_counters::record_key();
        let source = parsed_pkg
            .sources
            .get(file_path)
            .expect("ParsedPackage::sources contains every module file path")
            .as_bytes();
        let deps = self
            .module_deps
            .get(&(package_key.clone(), module_path.clone()))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        Some(crate::cache::typed::TypedModuleCacheKey::new(
            PackageName::from_package_key(package_key),
            module_path.clone(),
            self.cache_tag,
            source,
            deps,
        ))
    }
}

struct ModuleSummary {
    file_path: PathBuf,
    source_index: usize,
    typed_hit: Option<Module<Prime>>,
    typed_miss: bool,
    warnings: Option<ModuleWarningFacts>,
}

enum ModuleWarningFacts {
    Cached(crate::unused_code::ModuleWarningFacts),
    Fresh(crate::unused_code::ModuleWarningFacts),
}

struct PackageSummary<P: crate::ast::Phase> {
    lowered: PackageEntry<P>,
    modules: BTreeMap<PackageModuleKey, ModuleSummary>,
    schedule: crate::pass::resolve::ModuleSchedule<PackageModuleKey>,
    timings: Option<Recorder>,
    typed_hit_count: usize,
    typed_miss_count: usize,
    typed_cache_lookup: Duration,
}

struct ForcedLoweredModule<P: crate::ast::Phase> {
    warnings: Option<crate::unused_code::ModuleWarningFacts>,
    module_path: PackageModuleKey,
    entry: ModuleEntry<P>,
}

struct ScheduledTypecheckResult<P: crate::ast::Phase> {
    warnings: Vec<crate::unused_code::PackageWarning>,
    manifest_summary: PackageEntry<P>,
    package: Option<crate::pass::alpha_normalize::AlphaNormalizedPackage<Prime>>,
    forced_modules: usize,
    typed_cache_store: Duration,
    user_macro_timing: crate::pass::typecheck_core::UserMacroTimingSnapshot,
}

fn assemble_scheduled_typecheck_package<P>(
    normalized: crate::pass::alpha_normalize::AlphaNormalizedPackage<P>,
    typed_modules: BTreeMap<String, ModuleEntry<Prime>>,
    package_file: Option<crate::pass::resolve::PackageFileEntry<Prime>>,
) -> crate::pass::alpha_normalize::AlphaNormalizedPackage<Prime>
where
    P: crate::pass::visit_mut::TypecheckVisitPhase,
{
    normalized.renormalize_after(|_| Package::<Prime>::from_parts(typed_modules, package_file))
}

fn scheduled_typed_module_entry(file_path: PathBuf, module: Module<Prime>) -> ModuleEntry<Prime> {
    // A module typecheck may inject Prime-qualified imports and generated
    // aliases, whether it ran locally or arrived through the typed cache.
    // Build the one derived index from that exact transformed module.
    let scope = crate::pass::resolve::TopLevelScope::build(&module).unwrap_or_else(|error| {
        unreachable!("scheduled typechecking produced an invalid top-level scope: {error:?}")
    });
    ModuleEntry {
        file_path,
        module,
        scope,
    }
}

struct PackageCheckStoreResult {
    key: PackageKey,
    status: Option<&'static str>,
    duration: Duration,
    warning: Option<String>,
}

fn validate_source_package<P: Pipeline>(parsed_pkg: &ParsedPackage) -> Result<(), LocatedError> {
    P::validate_source_package(
        &parsed_pkg.root_dir,
        parsed_pkg.package_file.is_some(),
        &parsed_pkg.modules,
    )
}

fn build_package_summary<P: Pipeline>(
    package_key: &PackageKey,
    parsed_pkg: &ParsedPackage,
    cache_state: &TypedCacheState,
    timings: Option<&Recorder>,
    collect_warnings: bool,
) -> Result<(P::LoweringContext, PackageSummary<P::LoweredPhase>), LocatedError>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
{
    validate_source_package::<P>(parsed_pkg)?;
    let prepared_pkg = if parsed_pkg.package_file.is_none() {
        Some(force_parsed_package_bodies(parsed_pkg)?)
    } else {
        None
    };
    let parsed_pkg = prepared_pkg.as_ref().unwrap_or(parsed_pkg);

    let package_name = parsed_pkg
        .package_file
        .as_ref()
        .map(|e| PackageName::new(e.package_name.clone()));
    let context = P::lowering_context_named(
        &parsed_pkg.modules,
        parsed_pkg.package_file.as_ref().map(|e| &e.package_file),
        package_name.as_ref().map(PackageName::as_str),
    )?;

    let mut lowered_modules = Vec::with_capacity(parsed_pkg.modules.len());
    for (file_path, module) in &parsed_pkg.modules {
        let lowered =
            P::lower_module_with_context(&context, file_path.clone(), module.clone(), None)?;
        lowered_modules.push((file_path.clone(), lowered));
    }

    // A package-less module tree (no `*.pkg.kio`) is admitted here and
    // analysed for its own sake — typechecked and resolved against its
    // `import`-closure, with no package contract (env/bridge/export).
    // Modules exist independently of packages, so `kio check` / `kio test`
    // (and `kio repl` / `kio lsp`, which share this path) work on a bare
    // module tree as well as a package. `kio build` is unaffected: it
    // REQUIRES a package and rejects a package-less tree at its own
    // Phase-0 marker check (`cmd/build.rs`), before this shared path is
    // ever reached.

    let package_file_entry = match (
        &parsed_pkg.package_file,
        P::lowered_package_file_from_context(&context),
    ) {
        (Some(prev), Some(package_file)) => Some(PackageFileEntry {
            file_path: prev.file_path.clone(),
            package_name: prev.package_name.clone(),
            package_file,
        }),
        _ => None,
    };
    let package = Package::<P::LoweredPhase>::build_collected(
        &parsed_pkg.root_dir,
        lowered_modules,
        package_file_entry,
    )?;
    package.resolve_imports()?;
    package.check_no_value_cycles()?;
    package.check_binding_origins()?;

    let schedule = package.module_schedule(|path, _| PackageModuleKey::new(path.to_owned()));

    let cache = cache_state.cache_for(package_key);
    let mut modules = BTreeMap::new();
    let mut typed_hit_count = 0;
    let mut typed_miss_count = 0;
    let mut typed_cache_lookup = Duration::ZERO;
    for (source_index, (file_path, module)) in parsed_pkg.modules.iter().enumerate() {
        let module_path = package_storage_module_path(module, package_name.as_ref());
        let mut typed_hit = None;
        let mut typed_miss = false;
        let mut warnings = None;
        if let Some(key) = cache_state.key_for_active_cache(
            &cache,
            package_key,
            parsed_pkg,
            &module_path,
            file_path,
        ) {
            let lookup_start = Instant::now();
            let entry = cache.lookup_entry(&key, collect_warnings);
            typed_cache_lookup += lookup_start.elapsed();
            if let Some(entry) = entry {
                typed_hit_count += 1;
                typed_hit = Some(entry.module);
                warnings = entry
                    .warnings
                    .filter(|facts| {
                        facts.matches_source(
                            module_path.as_str(),
                            &module.path,
                            &parsed_pkg.sources[file_path],
                        )
                    })
                    .map(ModuleWarningFacts::Cached);
            } else {
                typed_miss = true;
                typed_miss_count += 1;
            }
        }
        modules.insert(
            module_path,
            ModuleSummary {
                file_path: file_path.clone(),
                source_index,
                typed_hit,
                typed_miss,
                warnings,
            },
        );
    }

    Ok((
        context,
        PackageSummary {
            lowered: PackageEntry {
                root_dir: parsed_pkg.root_dir.clone(),
                package,
            },
            modules,
            schedule,
            timings: timings.cloned(),
            typed_hit_count,
            typed_miss_count,
            typed_cache_lookup,
        },
    ))
}

fn typecheck_package_with_summary_scheduler<P: Pipeline>(
    package_key: &PackageKey,
    parsed_pkg: &ParsedPackage,
    context: &P::LoweringContext,
    mut summary: PackageSummary<P::LoweredPhase>,
    cache_state: &TypedCacheState,
    selection: SourceWarningSelection,
    reuse_validation: bool,
) -> Result<ScheduledTypecheckResult<P::LoweredPhase>, Vec<LocatedError>>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
    Module<P::LoweredPhase>: Send,
    Package<P::LoweredPhase>: Sync,
    crate::ast::Type<P::LoweredPhase>: Send + Sync,
{
    let collect_warnings = selection != SourceWarningSelection::NONE;
    let cache = cache_state.cache_for(package_key);
    let mut typed_modules: BTreeMap<String, ModuleEntry<Prime>> = BTreeMap::new();
    let mut typed_cache_store = Duration::ZERO;
    // A typed-cache hit skips a module's own typechecking, so the
    // optimization normally leaves that module's body un-forced and
    // un-lowered in `summary.lowered.package`. But a cache-*miss* module
    // is retyped, and retyping evaluates any user macro it imports
    // against the lowered body of the *defining* module. If that defining
    // module is a cache hit, its un-forced placeholder body would be
    // evaluated instead of the real macro, silently degrading the
    // result. So any module a cache-miss module transitively depends on
    // must also be force-lowered (its typed result still comes from the
    // cache; only its lowered body is needed). When every module hits,
    // this set is empty and the warm fast path is unaffected. Materialize the
    // complete set before constructing the typecheck scope: its content memos
    // and evaluator artifacts describe one immutable lowered package snapshot.
    let force_for_miss_consumers = if reuse_validation {
        Default::default()
    } else {
        force_lower_targets_for_miss_consumers(parsed_pkg, &summary.modules)
    };
    let mut forced_modules = 0;
    for level in &summary.schedule.levels {
        let force_targets: Vec<PackageModuleKey> = level
            .iter()
            .filter(|module_path| {
                let module = &summary.modules[*module_path];
                (!reuse_validation && module.typed_hit.is_none())
                    || (collect_warnings && module.warnings.is_none())
                    || force_for_miss_consumers.contains(*module_path)
            })
            .cloned()
            .collect();
        let forced_results: Vec<PackageStageResult<ForcedLoweredModule<P::LoweredPhase>>> =
            crate::maybe_par_iter!(force_targets)
                .map(|module_path| {
                    let result = force_and_lower_module::<P>(
                        parsed_pkg,
                        context,
                        &summary.modules,
                        module_path,
                        if summary.modules[module_path].warnings.is_none() {
                            selection
                        } else {
                            SourceWarningSelection::NONE
                        },
                    )
                    .map_err(one_stage_error);
                    PackageStageResult {
                        key: package_key.clone(),
                        result,
                    }
                })
                .collect();
        let errors = package_stage_errors(&forced_results);
        if !errors.is_empty() {
            return Err(errors);
        }
        forced_modules += forced_results.len();
        for result in forced_results {
            let module = result
                .result
                .expect("module errors returned before package update");
            if let Some(facts) = module.warnings {
                summary
                    .modules
                    .get_mut(&module.module_path)
                    .expect("forced module came from summary")
                    .warnings = Some(ModuleWarningFacts::Fresh(facts));
            }
            summary
                .lowered
                .package
                .replace_module(module.module_path.into_string(), module.entry);
        }
    }

    let normalized =
        crate::pass::alpha_normalize::alpha_normalize_owned_package(summary.lowered.package);
    let typecheck_scope = (!reuse_validation).then(|| {
        crate::pass::typecheck_core::PackageTypecheckScope::fresh_for_normalized_package(
            &normalized,
            std::sync::Arc::new(crate::pass::typecheck_core::TypeInterner::default()),
        )
    });
    #[cfg(feature = "surface")]
    if let (Some(recorder), Some(scope)) = (&summary.timings, &typecheck_scope) {
        use crate::timing::check::{Macros, Source};
        let sources = summary
            .modules
            .iter()
            .filter_map(|(key, m)| {
                let text = parsed_pkg.sources.get(&m.file_path)?;
                Some((
                    key.as_str().to_owned(),
                    Source::new(timings::label(&m.file_path, &parsed_pkg.root_dir), text),
                ))
            })
            .collect();
        scope.memo().observe_macros(
            scope.user_macro_artifacts(),
            Macros {
                recorder: recorder.clone(),
                sources,
            },
        );
    }
    let observed = summary.timings.as_ref().map(|recorder| {
        timings::ImportTiming::begin(recorder, normalized.package(), &summary.modules)
    });
    let checked = summary
        .schedule
        .check(
            true,
            || false,
            |module_path| {
                let module_summary = &summary.modules[module_path];
                let start = observed.as_ref().map(|_| Instant::now());
                let result = (|| {
                    let typed = match (&module_summary.typed_hit, &typecheck_scope) {
                        (Some(cached), _) => std::borrow::Cow::Borrowed(cached),
                        (None, None) => return Ok(None),
                        (None, Some(scope)) => {
                            let entry = normalized
                                .package()
                                .module(module_path.as_str())
                                .expect("forced module was inserted into package");
                            std::borrow::Cow::Owned(P::typecheck_module_with_typecheck_scope(
                                module_path.as_str(),
                                entry,
                                normalized.package(),
                                scope.clone(),
                            )?)
                        }
                    };
                    Ok(Some(typed))
                })();
                if let (Some(observed), Some(start)) = (&observed, start) {
                    observed.complete(
                        module_path.as_str(),
                        module_summary,
                        start,
                        reuse_validation || module_summary.typed_hit.is_some(),
                        result.is_err(),
                    );
                }
                (module_path.clone(), result)
            },
            |(_, result)| result.is_err(),
        )
        .expect("a non-cancellable check completes");
    // Commit in diagnostic order. A task ahead of a failing level must
    // never affect what a subsequent invocation reads from disk.
    for level in checked {
        let typecheck_results: Vec<PackageStageResult<_>> = crate::maybe_into_par_iter!(level)
            .map(|(path, checked)| {
                let module_path = &path;
                let result = checked.map(|typed| {
                    let Some(typed) = typed else {
                        return (path.clone(), None, Duration::ZERO);
                    };
                    let module_summary = &summary.modules[module_path];
                    let mut store_elapsed = Duration::ZERO;
                    let fresh_warnings = match &module_summary.warnings {
                        Some(ModuleWarningFacts::Fresh(facts))
                            if selection.bits() == SourceWarningSelection::ALL.bits() =>
                        {
                            Some(facts)
                        }
                        _ => None,
                    };
                    if (module_summary.typed_miss || fresh_warnings.is_some())
                        && let Some(key) = cache_state.key_for_active_cache(
                            &cache,
                            package_key,
                            parsed_pkg,
                            module_path,
                            &module_summary.file_path,
                        )
                    {
                        let store_start = Instant::now();
                        cache.store_entry(&key, &typed, fresh_warnings, module_summary.typed_miss);
                        store_elapsed = store_start.elapsed();
                    }
                    (
                        module_path.clone(),
                        typecheck_scope.as_ref().map(|_| {
                            scheduled_typed_module_entry(
                                module_summary.file_path.clone(),
                                typed.into_owned(),
                            )
                        }),
                        store_elapsed,
                    )
                });
                PackageStageResult {
                    key: package_key.clone(),
                    result,
                }
            })
            .collect();
        let errors = package_stage_errors(&typecheck_results);
        if !errors.is_empty() {
            return Err(errors);
        }
        for result in typecheck_results {
            let (module_path, entry, store_elapsed) = result
                .result
                .expect("typecheck errors returned before typed package update");
            typed_cache_store += store_elapsed;
            if let Some(entry) = entry {
                typed_modules.insert(module_path.into_string(), entry);
            }
        }
    }
    let package_file = typecheck_scope
        .as_ref()
        .map(|_| P::typecheck_package_file(normalized.package()))
        .transpose()
        .map_err(one_stage_error)?;
    let warning_facts = if collect_warnings {
        summary
            .modules
            .into_values()
            .map(|module| {
                let (ModuleWarningFacts::Cached(facts) | ModuleWarningFacts::Fresh(facts)) = module
                    .warnings
                    .expect("every module was forced or had cached warning facts");
                (module.file_path, facts)
            })
            .collect()
    } else {
        Vec::new()
    };
    let warnings = crate::unused_code::package_warnings(
        warning_facts,
        selection,
        parsed_pkg,
        normalized.package(),
    );
    Ok(ScheduledTypecheckResult {
        warnings,
        manifest_summary: PackageEntry {
            root_dir: summary.lowered.root_dir,
            package: Package::from_parts(
                BTreeMap::new(),
                normalized.package().package_file().cloned(),
            ),
        },
        package: package_file
            .map(|file| assemble_scheduled_typecheck_package(normalized, typed_modules, file)),
        forced_modules,
        typed_cache_store,
        user_macro_timing: typecheck_scope
            .as_ref()
            .map(|scope| scope.user_macro_timing_snapshot())
            .unwrap_or_default(),
    })
}

fn force_and_lower_module<P: Pipeline>(
    parsed_pkg: &ParsedPackage,
    context: &P::LoweringContext,
    summaries: &BTreeMap<PackageModuleKey, ModuleSummary>,
    module_path: &PackageModuleKey,
    selection: SourceWarningSelection,
) -> Result<ForcedLoweredModule<P::LoweredPhase>, LocatedError>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()>,
    P::LoweredPhase: Clone,
{
    let summary = summaries
        .get(module_path)
        .expect("force target came from package summary");
    let surface = match parsed_pkg.lazy_modules.get(&summary.file_path) {
        Some(lazy) => lazy.force_all().map_err(|error| LocatedError {
            file_path: summary.file_path.clone(),
            error,
        })?,
        None => parsed_pkg
            .modules
            .get(summary.source_index)
            .map(|(_, module)| module.clone())
            .expect("module summary source index came from ParsedPackage::modules"),
    };
    let mut operator_uses = Vec::new();
    let source_module = (selection != SourceWarningSelection::NONE).then(|| surface.clone());
    let lowered = P::lower_module_with_context(
        context,
        summary.file_path.clone(),
        surface,
        selection.operators().then_some(&mut operator_uses),
    )?;
    if let Err(error) = crate::pass::resolve::Resolver::check_module(&lowered) {
        return Err(LocatedError {
            file_path: summary.file_path.clone(),
            error,
        });
    }
    let scope =
        crate::pass::resolve::TopLevelScope::build(&lowered).map_err(|error| LocatedError {
            file_path: summary.file_path.clone(),
            error,
        })?;
    let warnings = source_module.map(|source_module| {
        crate::unused_code::module_warnings(
            &summary.file_path,
            &source_module,
            &parsed_pkg.sources[&summary.file_path],
            operator_uses.iter(),
            selection,
            || false,
        )
        .expect("command-line warning analysis cannot be canceled")
        .into_facts(selection.keep_fixes)
    });
    Ok(ForcedLoweredModule {
        warnings,
        module_path: module_path.clone(),
        entry: ModuleEntry {
            file_path: summary.file_path.clone(),
            module: lowered,
            scope,
        },
    })
}

/// Modules that must be force-lowered because a typed-cache *miss*
/// module transitively depends on them. A cache hit otherwise leaves a
/// module's body un-forced; that is safe only when nobody re-evaluates
/// that body. A retyped (miss) consumer does re-evaluate an imported
/// macro's defining-module body at compile time, so every module
/// reachable from a miss must carry its real lowered body even when its
/// own typed result is served from cache. Empty when nothing misses.
fn force_lower_targets_for_miss_consumers(
    parsed_pkg: &ParsedPackage,
    modules: &BTreeMap<PackageModuleKey, ModuleSummary>,
) -> BTreeSet<PackageModuleKey> {
    let package_name = parsed_pkg
        .package_file
        .as_ref()
        .map(|e| PackageName::new(e.package_name.clone()));
    let mut targets = BTreeSet::new();
    for (module_key, summary) in modules {
        if !summary.typed_miss {
            continue;
        }
        for dep in same_package_dependency_closure(module_key, parsed_pkg, package_name.as_ref()) {
            targets.insert(dep);
        }
    }
    targets
}

fn package_storage_module_path(
    module: &Module<Surface>,
    package_name: Option<&PackageName>,
) -> PackageModuleKey {
    let declared = declared_module_path(&module.path);
    package_storage_module_key(&declared, package_name)
}

fn package_storage_module_key(
    declared: &DeclaredModulePath,
    package_name: Option<&PackageName>,
) -> PackageModuleKey {
    PackageModuleKey::from_declared(declared, package_name)
}

fn materialize_parsed_package_modules(
    parsed_pkg: &ParsedPackage,
    materialize: impl Fn(&crate::pass::parser::LazyModule) -> Result<Module<Surface>, Error> + Sync,
) -> Result<ParsedPackage, LocatedError> {
    let prepared_results: Vec<Result<(PathBuf, Module<Surface>), LocatedError>> =
        crate::maybe_par_iter!(&parsed_pkg.modules)
            .map(
                |(file_path, module)| match parsed_pkg.lazy_modules.get(file_path) {
                    Some(lazy) => materialize(lazy)
                        .map(|forced| (file_path.clone(), forced))
                        .map_err(|error| LocatedError {
                            file_path: file_path.clone(),
                            error,
                        }),
                    None => Ok((file_path.clone(), module.clone())),
                },
            )
            .collect();
    let mut modules = Vec::with_capacity(prepared_results.len());
    for result in prepared_results {
        modules.push(result?);
    }
    Ok(ParsedPackage {
        root_dir: parsed_pkg.root_dir.clone(),
        modules,
        lazy_modules: parsed_pkg.lazy_modules.clone(),
        package_file: parsed_pkg.package_file.clone(),
        dep_files: parsed_pkg.dep_files.clone(),
        sources: parsed_pkg.sources.clone(),
    })
}

fn force_parsed_package_bodies(parsed_pkg: &ParsedPackage) -> Result<ParsedPackage, LocatedError> {
    materialize_parsed_package_modules(parsed_pkg, crate::pass::parser::LazyModule::force_all)
}

fn same_package_public_surfaces(
    parsed_pkg: &ParsedPackage,
) -> BTreeMap<PackageModuleKey, SurfaceFingerprint> {
    #[cfg(test)]
    typed_cache_work_counters::record_fingerprint();
    let package_name = parsed_pkg
        .package_file
        .as_ref()
        .map(|e| PackageName::new(e.package_name.clone()));
    let mut direct_fingerprints = BTreeMap::new();
    for (path, module) in &parsed_pkg.modules {
        direct_fingerprints.insert(
            package_storage_module_path(module, package_name.as_ref()),
            public_surface_fingerprint(module, &parsed_pkg.sources[path]),
        );
    }
    let known_modules: BTreeSet<PackageModuleKey> = direct_fingerprints.keys().cloned().collect();
    let mut deps_by_module: BTreeMap<PackageModuleKey, Vec<PackageModuleKey>> = BTreeMap::new();
    for (_, module) in &parsed_pkg.modules {
        let module_path = package_storage_module_path(module, package_name.as_ref());
        deps_by_module.insert(
            module_path,
            same_package_import_targets(module, package_name.as_ref(), &known_modules),
        );
    }

    compose_transitive_same_package_fingerprints(
        &direct_fingerprints,
        &deps_by_module,
        "same-package-public-surface",
    )
}

fn same_package_macro_impl_surfaces(
    parsed_pkg: &ParsedPackage,
) -> BTreeMap<PackageModuleKey, SurfaceFingerprint> {
    #[cfg(test)]
    typed_cache_work_counters::record_fingerprint();
    let package_name = parsed_pkg
        .package_file
        .as_ref()
        .map(|e| PackageName::new(e.package_name.clone()));
    let mut direct_fingerprints = BTreeMap::new();
    for (file_path, module) in &parsed_pkg.modules {
        let source = parsed_pkg
            .sources
            .get(file_path)
            .expect("ParsedPackage::sources contains every module file path");
        direct_fingerprints.insert(
            package_storage_module_path(module, package_name.as_ref()),
            source_fingerprint(source),
        );
    }
    let known_modules: BTreeSet<PackageModuleKey> = direct_fingerprints.keys().cloned().collect();
    let mut deps_by_module: BTreeMap<PackageModuleKey, Vec<PackageModuleKey>> = BTreeMap::new();
    for (_, module) in &parsed_pkg.modules {
        let module_path = package_storage_module_path(module, package_name.as_ref());
        deps_by_module.insert(
            module_path,
            same_package_import_targets(module, package_name.as_ref(), &known_modules),
        );
    }

    compose_transitive_same_package_fingerprints(
        &direct_fingerprints,
        &deps_by_module,
        "same-package-macro-impl",
    )
}

fn public_surface_fingerprint(module: &Module<Surface>, source: &str) -> SurfaceFingerprint {
    let entries = public_surface_entries(module, source);
    let mut h = blake3::Hasher::new();
    write_fingerprint_part(&mut h, b"module-public-surface");
    for entry in &entries {
        write_fingerprint_part(&mut h, entry.as_bytes());
    }
    finish_surface_fingerprint(h)
}

fn source_fingerprint(source: &str) -> SurfaceFingerprint {
    let mut h = blake3::Hasher::new();
    write_fingerprint_part(&mut h, b"module-source");
    write_fingerprint_part(&mut h, source.as_bytes());
    finish_surface_fingerprint(h)
}

fn compose_transitive_same_package_fingerprints(
    direct_fingerprints: &BTreeMap<PackageModuleKey, SurfaceFingerprint>,
    deps_by_module: &BTreeMap<PackageModuleKey, Vec<PackageModuleKey>>,
    context_tag: &str,
) -> BTreeMap<PackageModuleKey, SurfaceFingerprint> {
    direct_fingerprints
        .iter()
        .map(|(module_path, direct)| {
            let mut h = blake3::Hasher::new();
            write_fingerprint_part(&mut h, context_tag.as_bytes());
            write_fingerprint_part(&mut h, b"module");
            write_fingerprint_part(&mut h, module_path.as_str().as_bytes());
            write_fingerprint_part(&mut h, b"direct");
            write_fingerprint_part(&mut h, direct.as_str().as_bytes());

            let reachable = transitive_same_package_deps(module_path, deps_by_module);
            for dep_path in reachable {
                if &dep_path == module_path {
                    continue;
                }
                let Some(dep_fingerprint) = direct_fingerprints.get(&dep_path) else {
                    continue;
                };
                write_fingerprint_part(&mut h, b"dep");
                write_fingerprint_part(&mut h, dep_path.as_str().as_bytes());
                write_fingerprint_part(&mut h, dep_fingerprint.as_str().as_bytes());
            }

            (module_path.clone(), finish_surface_fingerprint(h))
        })
        .collect()
}

/// Computes one root's exact dependency closure without retaining a partial
/// result while that root is in progress. One traversal costs
/// `O((V + E) * log V)` time and `O(V)` scratch. Composing fingerprints for
/// all `V` modules therefore costs `O(V * (V + E) * log V)` time. The
/// per-root traversal keeps cyclic graphs traversal-order independent without
/// introducing an unmeasured SCC index or another persistent graph form.
fn transitive_same_package_deps(
    module_path: &PackageModuleKey,
    deps_by_module: &BTreeMap<PackageModuleKey, Vec<PackageModuleKey>>,
) -> BTreeSet<PackageModuleKey> {
    #[cfg(test)]
    typed_cache_work_counters::record_reachability_root();

    let mut visited = BTreeSet::from([module_path.clone()]);
    let mut pending = vec![module_path.clone()];
    while let Some(current) = pending.pop() {
        if let Some(deps) = deps_by_module.get(&current) {
            for dep in deps {
                if visited.insert(dep.clone()) {
                    pending.push(dep.clone());
                }
            }
        }
    }
    visited.remove(module_path);
    visited
}

fn write_fingerprint_part(h: &mut blake3::Hasher, bytes: &[u8]) {
    h.update(&(bytes.len() as u64).to_le_bytes());
    h.update(bytes);
}

fn finish_surface_fingerprint(h: blake3::Hasher) -> SurfaceFingerprint {
    SurfaceFingerprint::new(h.finalize().to_hex().to_string())
}

#[cfg(test)]
mod typed_cache_dependency_fingerprint_tests {
    use super::*;

    fn module_key(name: &str) -> PackageModuleKey {
        PackageModuleKey::new(name.to_owned())
    }

    fn fingerprint(value: &str) -> SurfaceFingerprint {
        SurfaceFingerprint::new(value.to_owned())
    }

    #[cfg(feature = "surface")]
    fn surface_fingerprint(source: &str) -> SurfaceFingerprint {
        let module = crate::pass::parser::parse(source).expect("module source parses");
        public_surface_fingerprint(&module, source)
    }

    #[cfg(feature = "surface")]
    fn cache_policy_fixture(
        root: &Path,
        package_cache_enabled: bool,
    ) -> (
        package_collection::ParsedPackageCollection,
        PackageKey,
        PackageModuleKey,
        PathBuf,
    ) {
        let package_path = root.join("pkg.pkg.kio");
        let module_path = root.join("src/main.kio");
        let cache = if package_cache_enabled {
            "cache \"out/cache/\";"
        } else {
            "cache ();"
        };
        let package_source = format!("pkg pkg; build {{ {cache} }} bridge {{ main; }}");
        let module_source = "mod main; pub fn run() -> . { () }";
        let package_file = crate::pass::parser::parse_package_file(&package_source, Some("pkg"))
            .expect("package source parses");
        let module = crate::pass::parser::parse(module_source).expect("module source parses");
        let module_key = package_storage_module_path(&module, Some(&PackageName::new("pkg")));
        let key = PackageKey {
            canonical_dir: root.to_path_buf(),
            package_name: "pkg".to_owned(),
        };
        let package = ParsedPackage {
            root_dir: root.to_path_buf(),
            modules: vec![(module_path.clone(), module)],
            lazy_modules: BTreeMap::new(),
            package_file: Some(PackageFileEntry {
                file_path: package_path.clone(),
                package_name: "pkg".to_owned(),
                package_file,
            }),
            dep_files: Vec::new(),
            sources: BTreeMap::from([
                (package_path, package_source),
                (module_path.clone(), module_source.to_owned()),
            ]),
        };
        (
            package_collection::ParsedPackageCollection {
                root: key.clone(),
                packages: BTreeMap::from([(key.clone(), package)]),
            },
            key,
            module_key,
            module_path,
        )
    }

    #[cfg(feature = "surface")]
    #[test]
    fn globally_disabled_typed_cache_does_no_dependency_or_key_work() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, module_key, module_path) =
            cache_policy_fixture(root.path(), true);
        typed_cache_work_counters::reset();

        let state = TypedCacheState::compute_with_policy(&workspace, "test", false);
        let parsed_pkg = workspace
            .packages
            .get(&package_key)
            .expect("fixture package");
        let cache = state.cache_for(&package_key);
        assert!(!cache.is_enabled());
        assert!(
            state
                .key_for_active_cache(&cache, &package_key, parsed_pkg, &module_key, &module_path,)
                .is_none()
        );
        assert!(state.module_deps.is_empty());
        assert_eq!(
            typed_cache_work_counters::snapshot(),
            typed_cache_work_counters::Counts::default()
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn package_disabled_typed_cache_does_no_dependency_or_key_work() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, module_key, module_path) =
            cache_policy_fixture(root.path(), false);
        typed_cache_work_counters::reset();

        let state = TypedCacheState::compute_with_policy(&workspace, "test", true);
        let parsed_pkg = workspace
            .packages
            .get(&package_key)
            .expect("fixture package");
        let cache = state.cache_for(&package_key);
        assert!(!cache.is_enabled());
        assert!(
            state
                .key_for_active_cache(&cache, &package_key, parsed_pkg, &module_key, &module_path,)
                .is_none()
        );
        assert!(state.module_deps.is_empty());
        assert_eq!(
            typed_cache_work_counters::snapshot(),
            typed_cache_work_counters::Counts::default()
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn whole_package_hit_skips_typed_module_dependency_work() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, _, _, _) = cache_policy_fixture(root.path(), true);
        let exercise = || {
            let check = || {
                analyze_parsed_workspace_with::<FullPipeline>(
                    &workspace,
                    true,
                    Duration::ZERO,
                    crate::cache::policy::caches_enabled(),
                    SourceWarningSelection::ALL,
                    None,
                )
                .expect("fixture checks")
            };
            typed_cache_work_counters::reset();
            assert!(check().root_package.is_some(), "first check types the root");
            assert!(typed_cache_work_counters::snapshot().fingerprints > 0);

            typed_cache_work_counters::reset();
            assert!(
                check().root_package.is_none(),
                "second check skips the root"
            );
            assert_eq!(
                typed_cache_work_counters::snapshot(),
                typed_cache_work_counters::Counts::default()
            );
        };
        // All dependency work must contribute to the same thread-local counter.
        #[cfg(feature = "parallel")]
        rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("single worker for dependency counters")
            .install(exercise);
        #[cfg(not(feature = "parallel"))]
        exercise();
    }

    #[cfg(feature = "surface")]
    #[test]
    fn enabled_typed_cache_prepares_dependencies_and_key() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, module_key, module_path) =
            cache_policy_fixture(root.path(), true);
        typed_cache_work_counters::reset();

        let state = TypedCacheState::compute_with_policy(&workspace, "test", true);
        let parsed_pkg = workspace
            .packages
            .get(&package_key)
            .expect("fixture package");
        let cache = state.cache_for(&package_key);
        assert!(cache.is_enabled());
        assert!(
            state
                .key_for_active_cache(&cache, &package_key, parsed_pkg, &module_key, &module_path,)
                .is_some()
        );
        let counts = typed_cache_work_counters::snapshot();
        assert!(counts.fingerprints > 0);
        assert!(counts.reachability_roots > 0);
        assert_eq!(counts.keys, 1);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn globally_disabled_package_check_cache_skips_source_hash_work() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, _, _) = cache_policy_fixture(root.path(), true);
        package_check_cache_work_counters::reset();

        let state = PackageCheckCacheState::compute_with_policy(&workspace, "test", false);

        assert!(state.cache_root(&package_key).is_none());
        assert!(state.source_hashes.is_empty());
        assert_eq!(package_check_cache_work_counters::snapshot(), 0);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn package_disabled_package_check_cache_skips_source_hash_work() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, _, _) = cache_policy_fixture(root.path(), false);
        package_check_cache_work_counters::reset();

        let state = PackageCheckCacheState::compute_with_policy(&workspace, "test", true);

        assert!(state.cache_root(&package_key).is_none());
        assert!(state.source_hashes.is_empty());
        assert_eq!(package_check_cache_work_counters::snapshot(), 0);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn enabled_package_check_cache_hashes_active_package_sources() {
        let root = tempfile::tempdir().expect("temporary package root");
        let (workspace, package_key, _, _) = cache_policy_fixture(root.path(), true);
        package_check_cache_work_counters::reset();

        let state = PackageCheckCacheState::compute_with_policy(&workspace, "test", true);

        assert!(state.cache_root(&package_key).is_some());
        assert!(state.source_hashes.contains_key(&package_key));
        assert_eq!(package_check_cache_work_counters::snapshot(), 1);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn alias_surface_fingerprint_tracks_target_and_visibility() {
        let baseline = surface_fingerprint("mod provider; pub type Field = origin.First;");
        assert_ne!(
            baseline,
            surface_fingerprint("mod provider; pub type Field = origin.Second;")
        );
        assert_ne!(
            baseline,
            surface_fingerprint("mod provider; pub(provider) type Field = origin.First;")
        );
        assert_eq!(
            baseline,
            surface_fingerprint("mod provider;\n/// A type alias.\npub type Field = origin.First;")
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn signature_imports_track_bindings_without_layout_or_grouping() {
        let original = surface_fingerprint(
            "mod relay; import a { type Token as T; fn make } import b { type Token as U }",
        );
        let rearranged = surface_fingerprint(
            "mod relay; import b { type Token as U } import a { fn make }\n\
             import a { // selected type\n type Token as T }",
        );
        let swapped = surface_fingerprint(
            "mod relay; import a { type Token as U; fn make } import b { type Token as T }",
        );
        assert_eq!(original, rearranged);
        assert_ne!(original, swapped);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn ordinary_function_bodies_do_not_change_the_public_surface_fingerprint() {
        let baseline = surface_fingerprint(
            "mod provider; fn helper() -> . { () } pub fn run() -> . { helper() }",
        );
        let body_edit = surface_fingerprint(
            "mod provider; fn helper() -> . { let ignored = (); ignored } pub fn run() -> . { let ignored = (); helper() }",
        );
        let signature_edit = surface_fingerprint(
            "mod provider; fn helper() -> . { () } pub fn run(value: .) -> . { value }",
        );

        assert_eq!(baseline, body_edit);
        assert_ne!(baseline, signature_edit);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn fold_public_surface_fingerprint_tracks_shape_and_callables() {
        let baseline = surface_fingerprint("mod provider; pub op_var [% %] { foldr add zero; };");
        let changed_shape =
            surface_fingerprint("mod provider; pub op_var [! !] { foldr add zero; };");
        let changed_callable =
            surface_fingerprint("mod provider; pub op_var [% %] { foldr sub zero; };");

        assert_ne!(baseline, changed_shape);
        assert_ne!(baseline, changed_callable);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn callable_segment_spans_do_not_enter_public_surface_fingerprints() {
        let compact = surface_fingerprint(
            "mod provider; pub op _ + _ { impl helpers.add; }; pub op_var [* *] { foldr helpers.push helpers.empty; finalize helpers.finish; };",
        );
        let shifted = surface_fingerprint(
            "mod provider;

pub op _ + _ {
  impl helpers.add;
};

pub op_var [* *] {
foldr helpers.push
helpers.empty;
finalize helpers.finish;
};",
        );

        assert_eq!(compact, shifted);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn fold_public_surface_fingerprint_tracks_mode() {
        let fold_fingerprint_and_spans = |source: &str| {
            let module = crate::pass::parser::parse(source).expect("module source parses");
            let crate::ast::Item::VariadicOperator(fold, _) = &module.items[0] else {
                panic!("expected variadic operator declaration");
            };
            (
                public_surface_fingerprint(&module, source),
                (
                    fold.meta.span,
                    fold.spec.initializer.span(),
                    fold.spec.step.span(),
                ),
            )
        };

        // Padding the shorter mode keywords keeps all declaration and callable
        // spans equal. Fingerprint differences therefore isolate the mode.
        let (left, left_spans) =
            fold_fingerprint_and_spans("mod provider; pub op_var [* *] { foldl  push seed; };");
        let (right, right_spans) =
            fold_fingerprint_and_spans("mod provider; pub op_var [* *] { foldr  push seed; };");
        let (right_one, right_one_spans) =
            fold_fingerprint_and_spans("mod provider; pub op_var [* *] { foldr1 push seed; };");
        assert_eq!(left_spans, right_one_spans);
        assert_eq!(right_spans, right_one_spans);

        assert_ne!(left, right);
        assert_ne!(left, right_one);
        assert_ne!(right, right_one);

        let importing_consumer_fingerprint = |provider_fingerprint: SurfaceFingerprint| {
            let consumer = module_key("consumer");
            let provider = module_key("provider");
            let mut direct = BTreeMap::new();
            direct.insert(consumer.clone(), fingerprint("unchanged-consumer"));
            direct.insert(provider.clone(), provider_fingerprint);
            let mut deps = BTreeMap::new();
            deps.insert(consumer.clone(), vec![provider.clone()]);
            deps.insert(provider, Vec::new());
            compose_transitive_same_package_fingerprints(&direct, &deps, "typed-module")
                .get(&consumer)
                .expect("consumer fingerprint")
                .clone()
        };

        let left_consumer = importing_consumer_fingerprint(left);
        let right_consumer = importing_consumer_fingerprint(right);
        let right_one_consumer = importing_consumer_fingerprint(right_one);
        assert_ne!(left_consumer, right_consumer);
        assert_ne!(left_consumer, right_one_consumer);
        assert_ne!(right_consumer, right_one_consumer);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn same_package_dependencies_come_only_from_import_clauses() {
        let module = crate::pass::parser::parse(
            "mod owner; import ops/core as ops; import bases as bases; import steps/push as steps; import finishes as finishes; import unused as unused; op _ + _ { impl ops.apply; }; op_var [* *] { foldr steps.apply bases.empty; finalize finishes.done; };",
        )
        .expect("fixed and variadic operator declarations parse");
        let known_modules = ["bases", "finishes", "ops/core", "steps/push", "unused"]
            .into_iter()
            .map(module_key)
            .collect();

        let actual = same_package_import_targets(&module, None, &known_modules);
        let expected = ["bases", "finishes", "ops/core", "steps/push", "unused"]
            .into_iter()
            .map(module_key)
            .collect::<Vec<_>>();

        assert_eq!(actual, expected);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn macro_module_retains_every_qualified_import_as_an_impl_dependency() {
        let module = crate::pass::parser::parse(
            "mod owner; import helpers/used as used; import helpers/unused as unused; macro demo : . -> . { impl used.build; };",
        )
        .expect("qualified implementation target parses");
        let known_modules = ["helpers/used", "helpers/unused"]
            .into_iter()
            .map(module_key)
            .collect();

        let actual = same_package_macro_import_targets(&module, None, &known_modules);

        assert_eq!(
            actual,
            vec![module_key("helpers/unused"), module_key("helpers/used")]
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn module_without_macros_does_not_retain_qualified_impl_dependencies() {
        let module = crate::pass::parser::parse(
            "mod owner; import helpers/selected {fn helper} import helpers/qualified as qualified; pure fn local(value: .) -> . { helper(value) }",
        )
        .expect("ordinary helper module parses");
        let known_modules = ["helpers/selected", "helpers/qualified"]
            .into_iter()
            .map(module_key)
            .collect();

        let actual = same_package_macro_import_targets(&module, None, &known_modules);

        assert_eq!(actual, vec![module_key("helpers/selected")]);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn macro_operator_retains_its_qualified_target_as_an_impl_dependency() {
        let module = crate::pass::parser::parse(
            "mod owner;
            import helpers/selected as selected;
            import helpers/unrelated as unrelated;
            op_macro # ._ { impl selected.echo; }",
        )
        .unwrap();
        let known = ["helpers/selected", "helpers/unrelated"]
            .into_iter()
            .map(module_key)
            .collect();
        assert_eq!(
            same_package_macro_import_targets(&module, None, &known),
            vec![module_key("helpers/selected")]
        );
    }

    #[test]
    fn transitive_composition_tracks_reachable_dependency_changes() {
        let a = module_key("a");
        let b = module_key("b");
        let c = module_key("c");
        let d = module_key("d");

        let mut direct = BTreeMap::new();
        direct.insert(a.clone(), fingerprint("a1"));
        direct.insert(b.clone(), fingerprint("b1"));
        direct.insert(c.clone(), fingerprint("c1"));
        direct.insert(d.clone(), fingerprint("d1"));

        let mut deps = BTreeMap::new();
        deps.insert(a.clone(), vec![b.clone()]);
        deps.insert(b.clone(), vec![c.clone()]);
        deps.insert(c.clone(), Vec::new());
        deps.insert(d.clone(), Vec::new());

        let baseline = compose_transitive_same_package_fingerprints(&direct, &deps, "test-context");

        let mut changed_transitive = direct.clone();
        changed_transitive.insert(c.clone(), fingerprint("c2"));
        let changed_transitive = compose_transitive_same_package_fingerprints(
            &changed_transitive,
            &deps,
            "test-context",
        );

        assert_ne!(baseline.get(&a), changed_transitive.get(&a));
        assert_ne!(baseline.get(&b), changed_transitive.get(&b));
        assert_ne!(baseline.get(&c), changed_transitive.get(&c));
        assert_eq!(baseline.get(&d), changed_transitive.get(&d));

        let mut changed_unrelated = direct.clone();
        changed_unrelated.insert(d.clone(), fingerprint("d2"));
        let changed_unrelated =
            compose_transitive_same_package_fingerprints(&changed_unrelated, &deps, "test-context");

        assert_eq!(baseline.get(&a), changed_unrelated.get(&a));
        assert_eq!(baseline.get(&b), changed_unrelated.get(&b));
        assert_eq!(baseline.get(&c), changed_unrelated.get(&c));
        assert_ne!(baseline.get(&d), changed_unrelated.get(&d));
    }

    #[test]
    fn every_root_of_a_three_cycle_has_the_complete_reachable_set() {
        let a = module_key("a");
        let b = module_key("b");
        let c = module_key("c");

        let mut deps = BTreeMap::new();
        deps.insert(a.clone(), vec![b.clone()]);
        deps.insert(b.clone(), vec![c.clone()]);
        deps.insert(c.clone(), vec![a.clone()]);

        for (root, expected) in [
            (a.clone(), BTreeSet::from([b.clone(), c.clone()])),
            (b.clone(), BTreeSet::from([a.clone(), c.clone()])),
            (c.clone(), BTreeSet::from([a.clone(), b.clone()])),
        ] {
            assert_eq!(transitive_same_package_deps(&root, &deps), expected);
        }

        let direct = BTreeMap::from([
            (a.clone(), fingerprint("a1")),
            (b.clone(), fingerprint("b1")),
            (c.clone(), fingerprint("c1")),
        ]);
        let baseline = compose_transitive_same_package_fingerprints(&direct, &deps, "cycle");
        for changed_module in [&a, &b, &c] {
            let mut changed = direct.clone();
            changed.insert(changed_module.clone(), fingerprint("changed"));
            let changed = compose_transitive_same_package_fingerprints(&changed, &deps, "cycle");
            for root in [&a, &b, &c] {
                assert_ne!(
                    baseline.get(root),
                    changed.get(root),
                    "{root:?} must include {changed_module:?} in its cycle closure"
                );
            }
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn parsed_mixed_cycle_moves_downstream_fingerprints_after_member_edit() {
        fn package(b_source: &str) -> ParsedPackage {
            let sources = [
                ("a.kio", "mod a; import b {fn run} pub fn run() -> . { () }"),
                ("b.kio", b_source),
                (
                    "c.kio",
                    "mod c; import a {fn run} pub fn step(left: ., right: .) -> . { left }",
                ),
                (
                    "d.kio",
                    "mod d; import c {fn step} pub fn run() -> . { () }",
                ),
                ("e.kio", "mod e; pub fn run() -> . { () }"),
            ];
            let mut modules = Vec::new();
            let mut source_map = BTreeMap::new();
            for (path, source) in sources {
                let path = PathBuf::from(path);
                modules.push((
                    path.clone(),
                    crate::pass::parser::parse(source).expect("module source parses"),
                ));
                source_map.insert(path, source.to_owned());
            }
            ParsedPackage {
                root_dir: PathBuf::new(),
                modules,
                lazy_modules: BTreeMap::new(),
                package_file: None,
                dep_files: Vec::new(),
                sources: source_map,
            }
        }

        let baseline = same_package_public_surfaces(&package(
            "mod b; import c as c; pub op _ + _ { impl c.step; }; pub fn run() -> . { () }",
        ));
        let changed = same_package_public_surfaces(&package(
            "mod b; import c as c; pub op _ + _ { impl c.step; }; pub fn run(value: .) -> . { value }",
        ));

        for module in ["a", "b", "c", "d"] {
            let module = module_key(module);
            assert_ne!(
                baseline.get(&module),
                changed.get(&module),
                "{module:?} must include the edited b surface through the a -> b -> c -> a cycle"
            );
        }
        let unrelated = module_key("e");
        assert_eq!(baseline.get(&unrelated), changed.get(&unrelated));
    }

    #[cfg(feature = "surface")]
    #[test]
    fn macro_impl_fingerprint_tracks_imported_helper_source() {
        fn parsed_module(path: &str, source: &str) -> (PathBuf, Module<Surface>) {
            let module_file =
                crate::pass::parser::parse_module_file(source).expect("module source parses");
            (PathBuf::from(path), module_file.module)
        }

        fn package(macro_source: &str, helper_source: &str) -> ParsedPackage {
            let macro_path = PathBuf::from("macros.kio");
            let helper_path = PathBuf::from("macro_util.kio");
            let modules = vec![
                parsed_module(macro_path.to_str().expect("utf8 path"), macro_source),
                parsed_module(helper_path.to_str().expect("utf8 path"), helper_source),
            ];
            ParsedPackage {
                root_dir: PathBuf::new(),
                modules,
                lazy_modules: BTreeMap::new(),
                package_file: None,
                dep_files: Vec::new(),
                sources: BTreeMap::from([
                    (macro_path, macro_source.to_owned()),
                    (helper_path, helper_source.to_owned()),
                ]),
            }
        }

        let macro_source = "mod macros;
import macro_util {fn helper}
pub macro poc : [A] A -> [B] B { impl helper; };
";
        let helper_source = "mod macro_util;
pub pure fn helper[A](value: A)[B] -> B { value }
";
        let baseline = same_package_macro_impl_surfaces(&package(macro_source, helper_source));
        let changed_helper = same_package_macro_impl_surfaces(&package(
            macro_source,
            "mod macro_util;
pub pure fn helper[A](value: A)[B] -> B { helper[A](value)[B] }
",
        ));
        let changed_declaration = same_package_macro_impl_surfaces(&package(
            "mod macros;
import macro_util {fn helper}
pub macro poc : [A] A -> [B] B { captures helper; impl helper; };
",
            helper_source,
        ));

        let macros = module_key("macros");
        assert_ne!(baseline.get(&macros), changed_helper.get(&macros));
        assert_ne!(baseline.get(&macros), changed_declaration.get(&macros));

        let qualified_macro_source = "mod macros;
import macro_util as util;
pub macro poc : [A] A -> [B] B { impl util.helper; };
";
        let qualified_baseline =
            same_package_macro_impl_surfaces(&package(qualified_macro_source, helper_source));
        let qualified_changed_helper = same_package_macro_impl_surfaces(&package(
            qualified_macro_source,
            "mod macro_util;
pub pure fn helper[A](value: A)[B] -> B { helper[A](value)[B] }
",
        ));
        assert_ne!(
            qualified_baseline.get(&macros),
            qualified_changed_helper.get(&macros),
            "a qualified macro implementation target must retain its helper body dependency"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn macro_schedule_change_keeps_the_lazy_surface_but_invalidates_the_impl() {
        fn package(source: &str) -> ParsedPackage {
            let path = PathBuf::from("macros.kio");
            let module_file = crate::pass::parser::parse_module_file_lazy(source)
                .expect("lazy macro source parses");
            ParsedPackage {
                root_dir: PathBuf::new(),
                modules: vec![(path.clone(), module_file.module)],
                lazy_modules: BTreeMap::new(),
                package_file: None,
                dep_files: Vec::new(),
                sources: BTreeMap::from([(path, source.to_owned())]),
            }
        }

        let late = package(
            "mod macros;
pub macro poc : [A] A -> [B] B { impl helper; };
",
        );
        let fills = package(
            "mod macros;
pub macro poc : [A] A -> [B] B { impl(fills) helper; };
",
        );
        let retargeted = package(
            "mod macros;
pub macro poc : [A] A -> [B] B { impl other_helper; };
",
        );
        let module = module_key("macros");
        let late_public = same_package_public_surfaces(&late);
        let fills_public = same_package_public_surfaces(&fills);
        let retargeted_public = same_package_public_surfaces(&retargeted);
        assert_eq!(
            late_public.get(&module),
            fills_public.get(&module),
            "the lazy public header must not classify the deferred implementation"
        );
        assert_eq!(
            late_public.get(&module),
            retargeted_public.get(&module),
            "the implementation target must not enter the public header fingerprint"
        );

        let late_impl = same_package_macro_impl_surfaces(&late);
        let fills_impl = same_package_macro_impl_surfaces(&fills);
        let retargeted_impl = same_package_macro_impl_surfaces(&retargeted);
        assert_ne!(
            late_impl.get(&module),
            fills_impl.get(&module),
            "the complete source fingerprint must invalidate consumers when the schedule changes"
        );
        assert_ne!(
            late_impl.get(&module),
            retargeted_impl.get(&module),
            "the complete source fingerprint must invalidate consumers when the target changes"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn trailing_descriptors_participate_in_lazy_public_surface_fingerprints() {
        fn surface(entries: &str) -> BTreeMap<PackageModuleKey, SurfaceFingerprint> {
            let source = format!(
                "mod macros; pub macro choose : [R] (. -> R) -> (. -> R) -> R {{ {entries} impl helper; }}"
            );
            let path = PathBuf::from("macros.kio");
            let parsed = crate::pass::parser::parse_module_file_lazy(&source).unwrap();
            same_package_public_surfaces(&ParsedPackage {
                root_dir: PathBuf::new(),
                modules: vec![(path.clone(), parsed.module)],
                lazy_modules: BTreeMap::new(),
                package_file: None,
                dep_files: Vec::new(),
                sources: BTreeMap::from([(path, source)]),
            })
        }
        let baseline = surface("block thunk; block product else;");
        for changed in [
            "",
            "block product; block product else;",
            "block thunk; block product otherwise;",
            "block product else; block thunk;",
        ] {
            assert_ne!(baseline, surface(changed), "{changed}");
        }
        assert_eq!(
            baseline,
            surface("block thunk; // descriptor comment\nblock product else;")
        );
    }
}

fn collect_same_package_import_fingerprints(
    module: &Module<Surface>,
    package_name: Option<&PackageName>,
    public_surfaces: &BTreeMap<PackageModuleKey, SurfaceFingerprint>,
    macro_impl_surfaces: &BTreeMap<PackageModuleKey, SurfaceFingerprint>,
    public_known_modules: &BTreeSet<PackageModuleKey>,
    macro_known_modules: &BTreeSet<PackageModuleKey>,
    deps: &mut Vec<TypedModuleDependency>,
) {
    for target_key in same_package_import_targets(module, package_name, public_known_modules) {
        if let Some(hash) = public_surfaces.get(&target_key) {
            deps.push(TypedModuleDependency::same_package_module(
                target_key,
                hash.clone(),
            ));
        }
    }
    for target_key in same_package_macro_import_targets(module, package_name, macro_known_modules) {
        if let Some(hash) = macro_impl_surfaces.get(&target_key) {
            deps.push(TypedModuleDependency::same_package_macro_module(
                target_key,
                hash.clone(),
            ));
        }
    }
}

fn same_package_import_targets(
    module: &Module<Surface>,
    package_name: Option<&PackageName>,
    known_modules: &BTreeSet<PackageModuleKey>,
) -> Vec<PackageModuleKey> {
    let mut targets = BTreeSet::new();
    for u in &module.imports {
        let target = match &u.kind {
            crate::ast::ImportKind::Selective { from, .. } => from,
            crate::ast::ImportKind::Qualified { path, .. } => path,
            crate::ast::ImportKind::Intrinsics | crate::ast::ImportKind::Comptime => continue,
        };
        let declared = declared_module_path(target);
        let target_key = package_storage_module_key(&declared, package_name);
        if known_modules.contains(&target_key) {
            targets.insert(target_key);
        }
    }
    targets.into_iter().collect()
}

fn same_package_dependency_closure(
    root: &PackageModuleKey,
    parsed_pkg: &ParsedPackage,
    package_name: Option<&PackageName>,
) -> BTreeSet<PackageModuleKey> {
    let mut known_modules = BTreeSet::new();
    let mut deps_by_module = BTreeMap::new();
    for (_, module) in &parsed_pkg.modules {
        let declared = declared_module_path(&module.path);
        let module_key = package_storage_module_key(&declared, package_name);
        known_modules.insert(module_key.clone());
    }
    for (_, module) in &parsed_pkg.modules {
        let declared = declared_module_path(&module.path);
        let module_key = package_storage_module_key(&declared, package_name);
        deps_by_module.insert(
            module_key,
            same_package_import_targets(module, package_name, &known_modules),
        );
    }
    let mut closure = transitive_same_package_deps(root, &deps_by_module);
    closure.insert(root.clone());
    closure
}

fn same_package_macro_import_targets(
    module: &Module<Surface>,
    package_name: Option<&PackageName>,
    known_modules: &BTreeSet<PackageModuleKey>,
) -> Vec<PackageModuleKey> {
    // Function bodies remain lazy here, so a selectively imported name may
    // be a macro called from a body we have not parsed yet. A local
    // macro implementation may also reach any qualified import through
    // its ordinary pure helper graph. Retain every qualified import when the
    // module declares a macro; narrowing that set requires a complete
    // body-level call-graph analysis, not just inspection of the impl path.
    let declares_macro = module
        .items
        .iter()
        .any(|item| matches!(item, crate::ast::Item::Macro(_, _)));
    let operator_macro_qualifiers: BTreeSet<_> = module
        .items
        .iter()
        .filter_map(|item| {
            let crate::ast::Item::Op(operator, _) = item else {
                return None;
            };
            let crate::ast::OpBody::Normal {
                kind: crate::ast::FixedOperatorKind::Macro,
                function,
                ..
            } = &operator.body
            else {
                return None;
            };
            match function.segments() {
                [qualifier, _] => Some(qualifier.as_str()),
                _ => None,
            }
        })
        .collect();
    let mut targets = BTreeSet::new();
    for u in &module.imports {
        let target = match &u.kind {
            crate::ast::ImportKind::Selective { from, .. } => from,
            crate::ast::ImportKind::Qualified { path, alias }
                if declares_macro || operator_macro_qualifiers.contains(alias.as_str()) =>
            {
                path
            }
            crate::ast::ImportKind::Qualified { .. }
            | crate::ast::ImportKind::Intrinsics
            | crate::ast::ImportKind::Comptime => continue,
        };
        let declared = declared_module_path(target);
        let target_key = package_storage_module_key(&declared, package_name);
        if known_modules.contains(&target_key) {
            targets.insert(target_key);
        }
    }
    targets.into_iter().collect()
}

// A client can copy a provider's normalized binders into an inferred type.
// Freshening a type binder consults occupied names throughout the item,
// including its deferred body. Only body-bearing signatures need this test.
fn signature_freshens_type_binder<Purity>(def: &crate::ast::FnDef<Surface, Purity>) -> bool {
    use crate::ast::{SignatureParam, Type};
    use crate::pass::alpha_normalize::type_binder_needs_fresh_name;

    fn freshens(ty: &Type, bound: &mut BTreeSet<String>) -> bool {
        match ty {
            Type::Forall { param, body, .. } => {
                if type_binder_needs_fresh_name(&param.name, !bound.insert(param.name.clone())) {
                    return true;
                }
                let result = freshens(body, bound);
                bound.remove(&param.name);
                result
            }
            Type::Function { param, ret, .. }
            | Type::Product {
                left: param,
                right: ret,
                ..
            }
            | Type::Sum {
                left: param,
                right: ret,
                ..
            } => freshens(param, bound) || freshens(ret, bound),
            Type::Path { args, .. } => args.iter().any(|arg| freshens(arg, bound)),
            Type::Unit { .. } | Type::Bottom { .. } | Type::Infer { .. } => false,
            Type::Goal { ext, .. } => match *ext {},
        }
    }

    let mut bound = BTreeSet::new();
    for param in &def.sig.params {
        let fresh = match param {
            SignatureParam::Type(param) => {
                type_binder_needs_fresh_name(&param.name, !bound.insert(param.name.clone()))
            }
            SignatureParam::Value(param) => {
                param.ty.as_ref().is_some_and(|ty| freshens(ty, &mut bound))
                    || param
                        .pattern
                        .as_ref()
                        .is_some_and(|pattern| freshens(&pattern.outer_type(), &mut bound))
            }
        };
        if fresh {
            return true;
        }
    }
    freshens(&def.ret, &mut bound)
}

fn public_surface_entries(module: &Module<Surface>, source: &str) -> Vec<String> {
    let mut entries = Vec::new();
    let mut depends_on_module_names = false;
    // A signature such as x.Token changes meaning when two imported
    // modules swap aliases, even though the reachable modules stay fixed.
    // Record each binding independently of comments and clause grouping.
    for import in &module.imports {
        match &import.kind {
            crate::ast::ImportKind::Selective { from, items } => {
                let provider = declared_module_path(from);
                for item in items {
                    entries.push(format!(
                        "select:{}:{}",
                        provider.as_str(),
                        crate::pretty::import_item_display(item)
                    ));
                }
            }
            crate::ast::ImportKind::Qualified { .. }
            | crate::ast::ImportKind::Intrinsics
            | crate::ast::ImportKind::Comptime => {
                entries.push(format!("import:{}", crate::pretty::pretty_import(import)));
            }
        }
    }
    for item in &module.items {
        match item {
            crate::ast::Item::FnDef(d) => {
                entries.push(format!(
                    "fn:{}:{}",
                    d.name,
                    crate::pretty::pretty_item_signature(item)
                ));
                if d.vis.is_pub() && signature_freshens_type_binder(d) {
                    let span = d.meta.span;
                    let bytes = &source.as_bytes()[span.start as usize..span.end as usize];
                    entries.push(format!("binder-scope:{}", blake3::hash(bytes)));
                }
            }
            crate::ast::Item::RecGroup(g, _) => {
                // Recursive wrappers reserve names against the entire module,
                // including deferred bodies outside the group.
                depends_on_module_names |= g.members.iter().any(|d| {
                    d.vis.is_pub()
                        && (d
                            .sig
                            .params
                            .iter()
                            .any(|p| matches!(p, crate::ast::SignatureParam::Type(_)))
                            || signature_freshens_type_binder(d))
                });
                for d in &g.members {
                    entries.push(format!(
                        "fn:{}:{}",
                        d.name,
                        crate::pretty::pretty_item_signature(&crate::ast::Item::FnDef(
                            d.clone().into_impure()
                        ))
                    ));
                }
            }
            crate::ast::Item::TypeRecGroup(group) => entries.push(format!(
                "type_rec_group:{}:{}",
                group
                    .members
                    .iter()
                    .map(|member| match member {
                        crate::ast::TypeRecMember::TypeAlias(alias) => alias.name.as_str(),
                        crate::ast::TypeRecMember::Newtype(newtype) => newtype.name.as_str(),
                        crate::ast::TypeRecMember::Labels(labels, _) => {
                            labels.type_alias_name.as_deref().unwrap_or("")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(","),
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::TypeAlias(a) => entries.push(format!(
                "type:{}:{}",
                a.name,
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::LiteralAlias(l, _) => entries.push(format!(
                "literal:{}:{}",
                l.name,
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::Newtype(d) => entries.push(format!(
                "newtype:{}:{}",
                d.name,
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::Labels(d, _) => entries.push(format!(
                "labels:{}:{}",
                d.type_alias_name.as_deref().unwrap_or(""),
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::Op(op, _) if op.vis.is_pub() => entries.push(format!(
                "op:{}:{}",
                crate::ast::OperatorDispatchKey::from_body(&op.body).render(),
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::VariadicOperator(fold, _) if fold.vis.is_pub() => {
                entries.push(format!(
                    "fold:{}:{}",
                    crate::ast::OperatorDispatchKey::from_variadic(fold).render(),
                    crate::pretty::pretty_item_signature(item)
                ))
            }
            crate::ast::Item::Macro(s, _) if s.vis.is_pub() => entries.push(format!(
                "macro:{}:{}",
                s.name,
                crate::pretty::pretty_macro_public_signature(s)
            )),
            // Host items are always public and part of the contract
            // surface, so they contribute to the public fingerprint.
            crate::ast::Item::HostType(h) => entries.push(format!(
                "host_type:{}:{}",
                h.name,
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::HostFn(h) => entries.push(format!(
                "host_fn:{}:{}",
                h.name,
                crate::pretty::pretty_item_signature(item)
            )),
            crate::ast::Item::Equiv(_, _)
            | crate::ast::Item::Op(_, _)
            | crate::ast::Item::VariadicOperator(_, _)
            | crate::ast::Item::Macro(_, _) => {}
        }
    }
    if depends_on_module_names {
        entries.push(format!("loop-scope:{}", blake3::hash(source.as_bytes())));
    }
    entries.sort();
    entries
}

impl PackageCheckCacheState {
    /// Compute source hashes for cache-enabled packages in the parsed
    /// workspace. `cache_tag` is the running pipeline's [`Pipeline::CACHE_TAG`].
    fn compute_with_policy(
        parsed_ws: &package_collection::ParsedPackageCollection,
        cache_tag: &'static str,
        caches_enabled: bool,
    ) -> Self {
        let cache_tag = PipelineTag::new(cache_tag);
        if !caches_enabled {
            return Self {
                source_hashes: BTreeMap::new(),
                cache_roots: crate::cache::roots::SemanticCacheRoots::empty(),
                cache_tag,
            };
        }
        let cache_roots = crate::cache::roots::SemanticCacheRoots::compute(parsed_ws);
        let mut source_hashes = BTreeMap::new();
        for (key, parsed_pkg) in &parsed_ws.packages {
            if cache_roots.root_for(key).is_none() {
                continue;
            }
            #[cfg(test)]
            package_check_cache_work_counters::record_source_hash();
            source_hashes.insert(
                key.clone(),
                crate::cache::package_check::source_hash(&parsed_pkg.sources),
            );
        }
        Self {
            source_hashes,
            cache_roots,
            cache_tag,
        }
    }

    fn cache_root(&self, key: &PackageKey) -> Option<&Path> {
        self.cache_roots.root_for(key)
    }

    fn cache_key(
        &self,
        key: &PackageKey,
        selection: SourceWarningSelection,
    ) -> crate::cache::package_check::PackageCheckCacheKey {
        crate::cache::package_check::PackageCheckCacheKey::for_warnings(
            PackageName::from_package_key(key),
            self.cache_tag,
            self.source_hash(key),
            selection,
        )
    }

    fn cache(&self, key: &PackageKey) -> crate::cache::package_check::PackageCheckCache {
        let Some(root) = self.cache_root(key) else {
            return crate::cache::package_check::PackageCheckCache::disabled();
        };
        crate::cache::package_check::PackageCheckCache::open(root.to_path_buf())
            .unwrap_or_else(|_| crate::cache::package_check::PackageCheckCache::disabled())
    }

    fn load_entry<P>(
        &self,
        cache: &crate::cache::package_check::PackageCheckCache,
        key: &PackageKey,
        selection: SourceWarningSelection,
    ) -> Option<crate::cache::package_check::PackageCheckEntry<P>>
    where
        P: crate::ast::Phase + serde::Serialize + serde::de::DeserializeOwned,
    {
        if !cache.is_enabled() {
            return None;
        }
        let lookup = |selection| {
            cache
                .lookup::<P>(&self.cache_key(key, selection))
                .ok()
                .flatten()
        };
        let exact = lookup(selection);
        if exact.is_some() || selection.bits() == SourceWarningSelection::ALL.bits() {
            return exact;
        }
        let mut complete = lookup(SourceWarningSelection::ALL)?;
        complete
            .warnings
            .retain(|warning| selection.contains(warning.kind));
        Some(complete)
    }

    /// Any successfully decoded entry for these sources and this pipeline
    /// witnesses validation. Its diagnostics belong to its own warning policy.
    fn has_validated_partial<P>(
        &self,
        cache: &crate::cache::package_check::PackageCheckCache,
        key: &PackageKey,
        requested: SourceWarningSelection,
    ) -> bool
    where
        P: crate::ast::Phase + serde::Serialize + serde::de::DeserializeOwned,
    {
        cache.is_enabled()
            && SourceWarningSelection::partial_selections()
                .filter(|candidate| candidate.bits() != requested.bits())
                .any(|candidate| {
                    cache
                        .lookup::<P>(&self.cache_key(key, candidate))
                        .ok()
                        .flatten()
                        .is_some()
                })
    }

    fn entry_for<P>(
        &self,
        _key: &PackageKey,
        package_file: Option<crate::pass::resolve::PackageFileEntry<P>>,
        warnings: Vec<crate::unused_code::PackageWarning>,
    ) -> crate::cache::package_check::PackageCheckEntry<P>
    where
        P: crate::ast::Phase + serde::Serialize,
    {
        crate::cache::package_check::PackageCheckEntry {
            package_file,
            warnings,
        }
    }

    /// A cache-enabled package's current source hash. Every package with an
    /// active cache root was hashed by `compute`, so the lookup never misses.
    fn source_hash(&self, key: &PackageKey) -> SourceHash {
        self.source_hashes
            .get(key)
            .expect("compute() hashed every package with an active cache root")
            .clone()
    }
}

fn declared_module_path(path: &crate::ast::ModulePath) -> DeclaredModulePath {
    DeclaredModulePath::new(module_path_key(path))
}

fn module_path_key(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|segment| segment.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lower_and_resolve<P: Pipeline>(
    parsed: &ParsedPackage,
) -> Result<PackageEntry<P::LoweredPhase>, LocatedError>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()> + Clone,
{
    let modules = parsed.modules.clone();
    let package_file_ast = parsed.package_file.as_ref().map(|e| e.package_file.clone());
    let package_name = parsed
        .package_file
        .as_ref()
        .map(|e| e.package_name.as_str());
    let (lowered_modules, lowered_package_file) =
        P::lower_package_named(modules, package_file_ast, package_name)?;

    resolve_lowered_package(parsed, lowered_modules, lowered_package_file)
}

#[cfg(all(feature = "surface", feature = "lsp"))]
type FullLspResolvedPackage = (
    PackageEntry<crate::ast::Lowered>,
    crate::pass::full::LspSourceDeclarations,
);

#[cfg(all(feature = "surface", feature = "lsp"))]
fn lower_and_resolve_full_lsp(
    parsed: &ParsedPackage,
    cancel_token: &crate::lsp::cancel::CancellationToken,
) -> Result<Option<FullLspResolvedPackage>, LocatedError> {
    let modules = parsed.modules.clone();
    let package_file_ast = parsed.package_file.as_ref().map(|e| e.package_file.clone());
    let package_name = parsed
        .package_file
        .as_ref()
        .map(|e| e.package_name.as_str());
    // Source-package validation has completed. Reusing its exact callable
    // projection keeps LSP facts consistent with the lowering scope.
    let Some((lowered_modules, lowered_package_file, callable_declarations)) =
        FullPipeline::lower_projected_package_named_for_lsp(
            modules,
            package_file_ast,
            package_name,
            || cancel_token.is_cancelled(),
        )?
    else {
        return Ok(None);
    };
    if cancel_token.is_cancelled() {
        return Ok(None);
    }
    let package = resolve_lowered_package(parsed, lowered_modules, lowered_package_file)?;
    Ok(Some((package, callable_declarations)))
}

#[cfg(all(feature = "surface", feature = "lsp"))]
fn resolve_lowered_package<P>(
    parsed: &ParsedPackage,
    lowered_modules: Vec<(PathBuf, Module<P>)>,
    lowered_package_file: Option<crate::ast::PackageFile<P>>,
) -> Result<PackageEntry<P>, LocatedError>
where
    P: ResolvePhase + crate::ast::Phase<ExprResolved = (), FnBody = crate::ast::Expr<P>> + Clone,
{
    // A package-less module tree (no `*.pkg.kio`) is admitted here: the
    // module tree is analysed for its own sake — typechecked and
    // resolved against its `import`-closure — without a package contract.
    // `Package::build` already accepts `None` for the package file (see
    // below). This is the analysis surface `kio repl` and `kio lsp`
    // operate on; `kio check` / `kio build` still require a package
    // file via their own marker check (see `build_package_summary`).
    // The package contract (`env` / `bridge` / `export`) is what a
    // *package file* declares; module-tree analysis needs none of it.

    let package_file_entry = match (&parsed.package_file, lowered_package_file) {
        (Some(prev), Some(package_file)) => Some(PackageFileEntry {
            file_path: prev.file_path.clone(),
            package_name: prev.package_name.clone(),
            package_file,
        }),
        _ => None,
    };
    let package =
        Package::<P>::build_collected(&parsed.root_dir, lowered_modules, package_file_entry)?;
    package.resolve_imports()?;
    package.check_no_value_cycles()?;
    package.check_in_body_resolution()?;
    Ok(PackageEntry {
        root_dir: parsed.root_dir.clone(),
        package,
    })
}

/// Project a dependency package's **contract surface** by lowering only
/// its *signatures*: every function body (and `rec`-group member body) is
/// discarded before lowering, and the surface-only auxiliary
/// declarations that contribute no contract entry are dropped. The digest
/// is therefore a pure function of the dependency's declared signature
/// surface, computed **without a function-body typecheck** — so it is
/// identical on `kio` (which lowers via [`FullPipeline`]) and `kio-prime`
/// (via [`PrimePipeline`]), even when the dependency's bodies use surface
/// forms the surface-less `kio-prime` lowering would otherwise reject
/// (see `specs/versioning.md` § Git-dependency contract gate and
/// [`select_contract_declarations`]).
#[cfg(feature = "cli")]
pub(crate) fn contract_snapshot_via_lower<P: Pipeline>(
    parsed: &ParsedPackage,
) -> Result<crate::sig::ContractSnapshot, LocatedError> {
    let mut modules = parsed.modules.clone();
    // Header and projection failures precede the Package's ordered checker.
    // Give those operations a stable source order as well.
    modules.sort_by(|(left_file, left), (right_file, right)| {
        left.path
            .segments
            .iter()
            .map(|segment| segment.as_str())
            .cmp(right.path.segments.iter().map(|segment| segment.as_str()))
            .then_with(|| left_file.cmp(right_file))
    });
    crate::pass::surface_registry::validate_sources(
        &parsed.root_dir,
        &modules,
        crate::file_kind::ModuleLayout::from_manifest(parsed.package_file.is_some()),
    )?;
    for (_, module) in &mut modules {
        normalize_projected_parameter_patterns(module);
    }
    validate_projected_rec_headers(&modules)?;
    crate::pass::surface_registry::filter_unsealed_contract_imports(&mut modules);
    for (file_path, module) in modules.iter_mut() {
        select_contract_declarations(module).map_err(|error| LocatedError {
            file_path: file_path.clone(),
            error,
        })?;
    }
    let lowered_modules = modules
        .into_iter()
        .map(|(file_path, module)| {
            P::lower_contract_module(module)
                .map(|module| (file_path.clone(), module))
                .map_err(|error| LocatedError { file_path, error })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let package_file_entry = parsed.package_file.as_ref().map(|prev| PackageFileEntry {
        file_path: prev.file_path.clone(),
        package_name: prev.package_name.clone(),
        package_file: crate::pass::contract::package_file(prev.package_file.clone()),
    });
    let package = Package::<P::ContractPhase>::build_without_bridge_validation(
        &parsed.root_dir,
        lowered_modules,
        package_file_entry,
    )?;
    package.resolve_imports()?;
    package.check_no_value_cycles()?;
    package.check_binding_origins()?;
    package.check_signature_resolution()?;
    crate::pass::typecheck_core::check_package_signatures(&package)?;
    package.validate_bridge_contract()?;
    Ok(crate::sig::ContractSnapshot::from_package(&package))
}

#[cfg(feature = "cli")]
fn validate_projected_rec_headers(
    modules: &[(PathBuf, Module<Surface>)],
) -> Result<(), LocatedError> {
    for (file_path, module) in modules {
        for item in &module.items {
            let crate::ast::Item::RecGroup(group, _) = item else {
                continue;
            };
            crate::pass::rec_headers::validate(group).map_err(|error| LocatedError {
                file_path: file_path.clone(),
                error,
            })?;
        }
    }
    Ok(())
}

#[cfg(feature = "cli")]
fn normalize_projected_parameter_patterns(module: &mut Module<Surface>) {
    for item in &mut module.items {
        match item {
            crate::ast::Item::FnDef(def) => {
                normalize_projected_signature_patterns(&mut def.sig);
            }
            crate::ast::Item::RecGroup(group, _) => {
                for member in &mut group.members {
                    normalize_projected_signature_patterns(&mut member.sig);
                }
            }
            _ => {}
        }
    }
}

#[cfg(feature = "cli")]
fn normalize_projected_signature_patterns(signature: &mut crate::ast::Signature<Surface>) {
    for param in &mut signature.params {
        let crate::ast::SignatureParam::Value(param) = param else {
            continue;
        };
        if let Some(pattern) = param.pattern.take() {
            param.ty = Some(pattern.outer_type());
        }
    }
}

/// Reduce a parsed Surface module to the **signature surface** a
/// dependency's contract is projected from, so it can be lowered for a
/// contract digest without lowering or typechecking function bodies.
///
/// - Function definitions retain their source header for the bodyless lowering
///   entrypoint. Surface parameter patterns
///   are replaced by the product type they declare, which is their complete
///   contribution to the signature.
/// - A `rec` group is surface-only *as an item*, but its members are
///   ordinary `fn` definitions whose signatures belong in the contract, so
///   each member is lifted out as a top-level `fn`. The
///   recursion structure is irrelevant once bodies are gone.
/// - Host types, host fns, and type aliases carry the contract directly.
///   Public newtypes are reduced to the same four-state host surface recorded
///   in a signature file; private newtypes pass through for visibility checks.
/// - The surface-only auxiliary declarations (`equiv`, `op`, `op_var`,
///   `lit`, `macro`) contribute no contract entry (see
///   `sig::surface::item_is_exported`), and `kio-prime`'s lowering rejects
///   them, so they are dropped: the result is the same contract on both
///   binaries.
/// - Compact nominal declarations retain their written grouping until the
///   bodyless lowerer expands their ordinary headers. That path applies the
///   same opaque projection before lowering payload types, then partitions
///   their surviving recursive graph with the ordinary contract policy.
#[cfg(feature = "cli")]
fn select_contract_declarations(module: &mut crate::ast::Module<Surface>) -> Result<(), Error> {
    use crate::ast::Item;
    let mut kept = Vec::with_capacity(module.items.len());
    for item in std::mem::take(&mut module.items) {
        match item {
            Item::FnDef(mut d) => {
                normalize_projected_signature_patterns(&mut d.sig);
                kept.push(Item::FnDef(d));
            }
            Item::RecGroup(group, _) => {
                for member in group.members {
                    let mut member = member.into_impure();
                    normalize_projected_signature_patterns(&mut member.sig);
                    kept.push(Item::FnDef(member));
                }
            }
            Item::TypeRecGroup(group) => {
                let members = group
                    .members
                    .into_iter()
                    .map(|member| match member {
                        crate::ast::TypeRecMember::TypeAlias(alias) => {
                            crate::ast::TypeRecMember::TypeAlias(alias)
                        }
                        crate::ast::TypeRecMember::Newtype(newtype) => {
                            let newtype = if newtype.is_host_exported() {
                                crate::sig::project_newtype_declaration(newtype)
                            } else {
                                newtype
                            };
                            crate::ast::TypeRecMember::Newtype(newtype)
                        }
                        member @ crate::ast::TypeRecMember::Labels(..) => member,
                    })
                    .collect();
                kept.push(Item::TypeRecGroup(crate::ast::TypeRecGroup {
                    members,
                    doc: group.doc,
                    source_layout: group.source_layout,
                    rec_span: group.rec_span,
                    open_brace_span: group.open_brace_span,
                    close_brace_span: group.close_brace_span,
                    deferred_rec_labels_diagnostic: group.deferred_rec_labels_diagnostic,
                    meta: group.meta,
                }));
            }
            Item::TypeAlias(alias) => {
                kept.push(Item::TypeAlias(alias));
            }
            Item::Newtype(newtype) => {
                let newtype = if newtype.is_host_exported() {
                    crate::sig::project_newtype_declaration(newtype)
                } else {
                    newtype
                };
                kept.push(Item::Newtype(newtype));
            }
            keep @ (Item::HostType(_) | Item::HostFn(_) | Item::Labels(..)) => {
                kept.push(keep);
            }
            Item::Equiv(..)
            | Item::Macro(..)
            | Item::LiteralAlias(..)
            | Item::Op(..)
            | Item::VariadicOperator(..) => {}
        }
    }
    module.items = kept;

    let type_module = Module {
        path: module.path.clone(),
        imports: module.imports.clone(),
        items: module
            .items
            .iter()
            .filter(|item| match item {
                Item::TypeRecGroup(group) => !group
                    .members
                    .iter()
                    .any(|member| matches!(member, crate::ast::TypeRecMember::Labels(..))),
                Item::TypeAlias(_) | Item::Newtype(_) | Item::HostType(_) => true,
                _ => false,
            })
            .cloned()
            .collect(),
        meta: module.meta.clone(),
        doc: module.doc.clone(),
    };
    let mut analyses =
        crate::pass::resolve::projected_surface_type_rec_analyses(&type_module)?.into_iter();
    let mut partitioned = Vec::with_capacity(module.items.len());
    for item in std::mem::take(&mut module.items) {
        let Item::TypeRecGroup(group) = item else {
            partitioned.push(item);
            continue;
        };
        if group
            .members
            .iter()
            .any(|member| matches!(member, crate::ast::TypeRecMember::Labels(..)))
        {
            partitioned.push(Item::TypeRecGroup(group));
            continue;
        }
        let (analyzed_span, analysis) = analyses
            .next()
            .expect("one projection analysis per recursive group");
        debug_assert_eq!(analyzed_span, group.meta.span);
        let analysis = analysis.expect(
            "labels-free contract projection preserves an identity-owner recursive partition",
        );
        partitioned.extend(crate::pass::resolve::emit_type_rec_partition(
            group, &analysis,
        ));
    }
    debug_assert!(analyses.next().is_none());
    module.items = partitioned;
    Ok(())
}

/// Side map (path → original source text) needed by
/// `report_located` to render `<file>:<line>:<col>: <message>`
/// diagnostics for any error that escapes after parsing.
pub type SourceMap = HashMap<PathBuf, String>;

#[cfg(feature = "surface")]
pub(crate) struct PreparedTestPackage<P: crate::pass::visit_mut::TypecheckVisitPhase> {
    pub(crate) package: crate::pass::alpha_normalize::AlphaNormalizedPackage<P>,
    pub(crate) warnings: Vec<crate::unused_code::PackageWarning>,
    pub(crate) sources: SourceMap,
}

/// Walk and parse the workspace rooted at `cwd`, reporting any walk /
/// parse failure to stderr and mapping it to its exit code. `kio test`
/// walks once (to census `equiv` blocks) before choosing the no-equiv
/// fast path or the discharge path, so the walk is exposed on its own.
#[cfg(feature = "surface")]
pub(crate) fn walk_or_report(
    cwd: &Path,
    overlay: &package_collection::SourceOverlay,
) -> Result<package_collection::ParsedPackageCollection, ExitCode> {
    match package_collection::walk_with_overlay(cwd, overlay) {
        Ok(workspace) => Ok(workspace),
        Err((walk_err, partial_sources)) => {
            let mut sources: HashMap<PathBuf, String> = HashMap::new();
            for (path, source) in partial_sources {
                sources.insert(path, source);
            }
            if let package_collection::WalkError::Parse {
                path, source_text, ..
            } = &walk_err
            {
                sources.insert(path.clone(), source_text.clone());
            }
            let diag = walk_err.into_located();
            Err(report_located(&sources, diag))
        }
    }
}

/// Lower and resolve an already-walked workspace into the root
/// package's typed-but-unsubstituted [`Lowered`](crate::ast::Lowered)
/// AST for `kio test`'s discharge path — deliberately stopping before
/// the `Lowered → Prime` substitution so `Item::Equiv` survives for the
/// runner to read (unlike [`analyze_parsed_workspace_with`], which
/// substitutes and validates). Paired with [`walk_or_report`] so
/// `kio test` walks once for both the equiv census and this step.
#[cfg(feature = "surface")]
pub(crate) fn prepare_resolved_package_from_walked<P: Pipeline>(
    parsed_ws: &package_collection::ParsedPackageCollection,
    selection: SourceWarningSelection,
) -> Result<PreparedTestPackage<P::LoweredPhase>, ExitCode>
where
    P::LoweredPhase: ResolvePhase,
    P::LoweredPhase: crate::ast::Phase<ExprResolved = ()> + Clone,
{
    let mut sources: HashMap<PathBuf, String> = HashMap::new();
    for pkg in parsed_ws.packages.values() {
        for (path, source) in &pkg.sources {
            sources.insert(path.clone(), source.clone());
        }
    }

    let cache_state = TypedCacheState::disabled(P::CACHE_TAG);
    let mut root_summary: Option<(P::LoweringContext, PackageSummary<P::LoweredPhase>)> = None;

    // Every package is lowered so a build error anywhere in the workspace
    // surfaces, but only the root's summary is kept — `kio test`
    // discharges the root package.
    for (key, parsed_pkg) in &parsed_ws.packages {
        let (context, summary) =
            match build_package_summary::<P>(key, parsed_pkg, &cache_state, None, false) {
                Ok(value) => value,
                Err(diag) => return Err(report_located(&sources, diag)),
            };
        if key == &parsed_ws.root {
            root_summary = Some((context, summary));
        }
    }

    let (context, mut summary) = root_summary.expect("workspace always contains its root package");
    let parsed_root = parsed_ws
        .packages
        .get(&parsed_ws.root)
        .expect("workspace always contains its root package");
    let module_paths: Vec<PackageModuleKey> = summary.modules.keys().cloned().collect();
    let mut warnings = Vec::new();
    for module_path in module_paths {
        let forced = match force_and_lower_module::<P>(
            parsed_root,
            &context,
            &summary.modules,
            &module_path,
            selection,
        ) {
            Ok(forced) => forced,
            Err(diag) => return Err(report_located(&sources, diag)),
        };
        warnings.extend(
            forced
                .warnings
                .map(|facts| (forced.entry.file_path.clone(), facts)),
        );
        summary
            .lowered
            .package
            .replace_module(forced.module_path.into_string(), forced.entry);
    }

    let warnings = crate::unused_code::package_warnings(
        warnings,
        selection,
        parsed_root,
        &summary.lowered.package,
    );
    Ok(PreparedTestPackage {
        warnings,
        package: crate::pass::alpha_normalize::alpha_normalize_owned_package(
            summary.lowered.package,
        ),
        sources,
    })
}

#[cfg(feature = "surface")]
pub(crate) fn report_located(sources: &HashMap<PathBuf, String>, diag: LocatedError) -> ExitCode {
    let source = sources
        .get(&diag.file_path)
        .map(|s| s.as_str())
        .unwrap_or("");
    eprint_error_with_sources(&diag.file_path, source, sources, &diag.error);
    diag.error.exit_code()
}

pub(crate) fn report_analysis_failure(failure: &AnalysisFailure) -> ExitCode {
    let diag = failure.primary_error();
    let source = failure
        .sources
        .get(&diag.file_path)
        .map(|s| s.as_str())
        .unwrap_or("");
    eprint_error_with_sources(&diag.file_path, source, &failure.sources, &diag.error);
    diag.error.exit_code()
}

/// As [`report_analysis_failure`], but renders the diagnostic into a
/// `String` (with a trailing newline, matching the `eprintln!` form)
/// rather than printing to stderr. Used by the multi-package fan-out so
/// each package's diagnostics can be buffered and replayed in input
/// order (`cmd::package_fanout`).
pub(crate) fn render_analysis_failure(failure: &AnalysisFailure, buf: &mut String) -> ExitCode {
    render_analysis_failure_from(failure, diagnostic_display_root().as_deref(), buf)
}

pub(crate) fn render_analysis_failure_from(
    failure: &AnalysisFailure,
    display_root: Option<&Path>,
    buf: &mut String,
) -> ExitCode {
    let diag = failure.primary_error();
    let source = failure
        .sources
        .get(&diag.file_path)
        .map(|s| s.as_str())
        .unwrap_or("");
    let color = crate::diagnostic::ColorMode::for_stderr();
    buf.push_str(&crate::diagnostic::render_with_sources(
        &diag.file_path,
        source,
        &failure.sources,
        display_root,
        &diag.error,
        color,
    ));
    buf.push('\n');
    diag.error.exit_code()
}

pub(crate) fn eprint_error(path: &Path, source: &str, err: &Error) {
    let color = crate::diagnostic::ColorMode::for_stderr();
    eprintln!(
        "{}",
        crate::diagnostic::render(&display_path(path), source, err, color)
    );
}

fn eprint_error_with_sources(
    path: &Path,
    source: &str,
    sources: &HashMap<PathBuf, String>,
    err: &Error,
) {
    let color = crate::diagnostic::ColorMode::for_stderr();
    let display_root = diagnostic_display_root();
    eprintln!(
        "{}",
        crate::diagnostic::render_with_sources(
            path,
            source,
            sources,
            display_root.as_deref(),
            err,
            color,
        )
    );
}

/// As [`eprint_error`], but renders into `buf` (with a trailing newline,
/// matching the `eprintln!` form) rather than printing to stderr. Used by
/// `cmd::sig`, which captures diagnostics into a buffer.
pub(crate) fn render_error(path: &Path, source: &str, err: &Error, buf: &mut String) {
    let color = crate::diagnostic::ColorMode::for_stderr();
    buf.push_str(&crate::diagnostic::render(
        &display_path(path),
        source,
        err,
        color,
    ));
    buf.push('\n');
}

fn diagnostic_display_root() -> Option<PathBuf> {
    std::env::current_dir()
        .ok()
        .and_then(|cwd| std::fs::canonicalize(&cwd).ok().or(Some(cwd)))
}

fn display_path(path: &Path) -> String {
    let display_root = diagnostic_display_root();
    display_path_from_root(path, display_root.as_deref())
}

#[cfg(test)]
mod analysis_failure_render_tests {
    use super::*;
    use crate::pass::resolve::LocatedError;
    use crate::span::Span;

    #[test]
    fn analysis_failure_renderer_uses_the_exact_related_source() {
        let caller_path = PathBuf::from("caller.kio");
        let provider_path = PathBuf::from("provider.kio");
        let caller = "fn use(value: Wrap(_)) { value }\n";
        let provider = "pub type Wrap[T] = [A] T -> A;\n";
        let hole = caller.find('_').expect("hole") as u32;
        let binder = provider.find('A').expect("binder") as u32;
        let failure = AnalysisFailure::from_error(
            LocatedError {
                file_path: caller_path.clone(),
                error: Error::type_(Span::new(hole, hole + 1), "invalid placeholder")
                    .with_secondary_in_file(
                        provider_path.clone(),
                        Span::new(binder, binder + 1),
                        "provider binder",
                    ),
            },
            HashMap::from([
                (caller_path, caller.to_owned()),
                (provider_path, provider.to_owned()),
            ]),
        );

        let mut rendered = String::new();
        assert_eq!(
            render_analysis_failure(&failure, &mut rendered),
            ExitCode::Type
        );
        assert!(rendered.contains("provider.kio:1:"), "{rendered}");
        assert!(
            rendered.contains("pub type Wrap[T] = [A] T -> A;"),
            "{rendered}"
        );
        assert!(rendered.contains("provider binder"), "{rendered}");
    }

    #[test]
    fn analysis_failure_same_file_route_matches_the_compatibility_renderer() {
        let path = PathBuf::from("caller.kio");
        let source = "fn caller() { bad }\n";
        let error = Error::type_(Span::new(14, 17), "invalid value")
            .with_secondary(Span::new(3, 9), "defined here");
        let failure = AnalysisFailure::from_error(
            LocatedError {
                file_path: path.clone(),
                error: error.clone(),
            },
            HashMap::from([(path.clone(), source.to_owned())]),
        );
        let mut rendered = String::new();
        render_analysis_failure(&failure, &mut rendered);
        let expected = format!(
            "{}\n",
            crate::diagnostic::render(
                &display_path(&path),
                source,
                &error,
                crate::diagnostic::ColorMode::for_stderr(),
            )
        );
        assert_eq!(rendered, expected);
    }
}

#[cfg(all(test, feature = "prime", feature = "cli"))]
mod prime_only_contract_surface_tests {
    use super::*;

    fn prime_contract(source: &str) -> Result<crate::sig::ContractSnapshot, LocatedError> {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(tmp.path().join("dep.pkg.kio"), "pkg dep; bridge { **; }").unwrap();
        std::fs::write(tmp.path().join("src/api.kio"), format!("mod api; {source}")).unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("parse dependency");
        let dep = parsed.packages.get(&parsed.root).unwrap();
        contract_snapshot_via_lower::<crate::prime::pipeline::PrimePipeline>(dep)
    }

    #[test]
    fn compact_nominal_contracts_expand_without_surface_frontend() {
        for (compact, explicit) in [
            (
                "pub type { Field[A]: A; }",
                "pub type { Field[A]: A { pub mk; pub get; }; }",
            ),
            (
                "pub rec type { Left: . | Left; Right: . | Right; }",
                "pub rec type { Left: . | Left { pub mk; pub get; }; } \
                 pub rec type { Right: . | Right { pub mk; pub get; }; }",
            ),
            (
                "rec { pub type Tree = Branch; \
                 pub type { Branch: . | Tree; Detached: .; }; }",
                "pub type { Detached: . { pub mk; pub get; }; } \
                 rec { pub type Tree = Branch; \
                 pub type { Branch: . | Tree { pub mk; pub get; }; }; }",
            ),
        ] {
            let compact = prime_contract(compact).expect("compact contract");
            let explicit = prime_contract(explicit).expect("explicit contract");
            assert_eq!(compact, explicit);
            assert_eq!(
                crate::sig::contract_digest(&compact),
                crate::sig::contract_digest(&explicit)
            );
        }
    }

    #[test]
    fn compact_opaque_contract_erases_payload_before_prime_lowering() {
        let expected =
            prime_contract("pub type { Token: . { mk; get; }; } pub type Owner = Token;").unwrap();
        for declaration in [
            "pub type Owner = { Token: Missing { mk; get; }; };",
            "pub type Owner = { Token: . & _ { mk; get; }; };",
            "pub type Owner = { Token<Unused>: . { mk; get; }; };",
            "pub rec type Owner = { Token: Token -> . { mk; get; }; };",
            "pub rec type Owner = { Token: . { mk; get; }; };",
        ] {
            assert_eq!(
                prime_contract(declaration).expect("opaque compact contract"),
                expected,
                "{declaration}"
            );
        }
    }

    #[test]
    fn compact_exposed_contract_preserves_missing_rec_and_type_errors() {
        for (source, expected) in [
            ("pub type { Tree: . | Tree; }", "rec"),
            ("pub type { Tree: . | Tree[.]; }", "argument"),
            ("pub type { Tree: Tree -> .; }", "positive"),
            ("pub rec type Loop = Loop & { Token: .; };", "boundary"),
            ("pub type Choice = { Tag: .; } | { Tag: .; };", "duplicate"),
        ] {
            let error = prime_contract(source).expect_err("invalid exposed recursive contract");
            let message = error.error.diag().1;
            assert!(message.contains(expected), "{source}: {error:?}");
        }
    }

    #[test]
    fn projected_recursive_group_repartitions_without_surface_frontend() {
        let mut module = crate::pass::parser::parse(
            "mod api; rec { pub type { Public : Private { mk; get; }; }; type { Private : Public { mk; get; }; }; }",
        )
        .expect("parse Kio'-shaped module");
        select_contract_declarations(&mut module)
            .expect("Prime-only contract projection repartitions the group");

        assert!(
            module
                .items
                .iter()
                .all(|item| !matches!(item, crate::ast::Item::TypeRecGroup(_))),
            "erasing the public opaque payload makes the group acyclic"
        );
        let names = module
            .items
            .iter()
            .filter_map(|item| match item {
                crate::ast::Item::Newtype(newtype) => Some(newtype.name.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(names, ["Public", "Private"]);
    }
}

#[cfg(all(test, feature = "surface", feature = "prime", feature = "cli"))]
mod contract_surface_tests {
    use super::*;
    use crate::ast::Item;
    use crate::error::Error;
    use crate::pass::full::FullPipeline;
    use crate::prime::pipeline::PrimePipeline;

    #[test]
    fn opaque_nominal_contract_ignores_hidden_payload_validation() {
        let mut baseline = None;
        for declaration in [
            "pub type { Token: . { mk; get; }; }",
            "pub type { Token: Missing { mk; get; }; }",
            "pub type { Token: . & _ { mk; get; }; }",
            "pub type { Token<Unused>: . { mk; get; }; }",
            "pub rec type { Token: Token -> . { mk; get; }; }",
            "pub rec type { Token: . { mk; get; }; }",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::create_dir(tmp.path().join("src")).unwrap();
            std::fs::write(tmp.path().join("dep.pkg.kio"), "pkg dep; bridge { **; }").unwrap();
            std::fs::write(
                tmp.path().join("src/api.kio"),
                format!("mod api; {declaration}"),
            )
            .unwrap();
            let parsed = crate::package_collection::walk(tmp.path()).expect("parse dependency");
            let dep = parsed.packages.get(&parsed.root).unwrap();
            for snapshot in [
                contract_snapshot_via_lower::<FullPipeline>(dep),
                contract_snapshot_via_lower::<PrimePipeline>(dep),
            ] {
                let snapshot = snapshot.unwrap_or_else(|error| {
                    panic!(
                        "opaque payload must be erased before validation: {declaration}: {error:?}"
                    )
                });
                if let Some(expected) = &baseline {
                    assert_eq!(&snapshot, expected, "hidden payload: {declaration}");
                } else {
                    baseline = Some(snapshot);
                }
            }
        }
    }

    #[test]
    fn public_nominal_contract_checks_exposed_payload_names() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(tmp.path().join("dep.pkg.kio"), "pkg dep; bridge { **; }").unwrap();
        std::fs::write(
            tmp.path().join("src/api.kio"),
            "mod api; pub type { Token: Missing { pub mk; pub get; }; }",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("parse dependency");
        let dep = parsed.packages.get(&parsed.root).unwrap();
        for result in [
            contract_snapshot_via_lower::<FullPipeline>(dep),
            contract_snapshot_via_lower::<PrimePipeline>(dep),
        ] {
            assert!(
                result.is_err(),
                "an exposed unresolved payload must be checked"
            );
        }
    }

    #[test]
    fn compact_opaque_contracts_match_explicit_payload_erasure() {
        for (compact, explicit) in [
            (
                "pub type Owner = { Token: Missing { mk; get; }; };",
                "pub type { Token: Missing { mk; get; }; } pub type Owner = Token;",
            ),
            (
                "pub type Owner = { Token: . & _ { mk; get; }; };",
                "pub type { Token: . & _ { mk; get; }; } pub type Owner = Token;",
            ),
            (
                "pub type Owner = { Token<Unused>: . { mk; get; }; };",
                "pub type { Token<Unused>: . { mk; get; }; } pub type Owner = Token;",
            ),
            (
                "pub rec type Owner = { Token: Token -> . { mk; get; }; };",
                "pub rec type { Token: Token -> . { mk; get; }; } pub type Owner = Token;",
            ),
            (
                "pub rec type Owner = { Token: . { mk; get; }; };",
                "pub rec type { Token: . { mk; get; }; } pub type Owner = Token;",
            ),
        ] {
            let compact_source = format!("mod api; {compact}");
            let explicit_source = format!("mod api; {explicit}");
            let compact = projected_contracts_for_modules(&[("api.kio", &compact_source)]);
            let explicit = projected_contracts_for_modules(&[("api.kio", &explicit_source)]);
            let expected = explicit[0].as_ref().expect("explicit full contract");
            for snapshot in compact.iter().chain(explicit.iter()) {
                assert_eq!(snapshot.as_ref().expect("opaque contract"), expected);
            }
        }
    }

    #[test]
    fn compact_nominal_unsealed_contract_matches_explicit_public_roles() {
        let snapshot = |declaration: &str| {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::create_dir(tmp.path().join("src")).unwrap();
            std::fs::write(tmp.path().join("dep.pkg.kio"), "pkg dep; bridge { **; }").unwrap();
            std::fs::write(
                tmp.path().join("src/fields.kio"),
                format!("mod fields; {declaration}"),
            )
            .unwrap();
            std::fs::write(
                tmp.path().join("src/api.kio"),
                "mod api; import fields {type Field} pub type Export = Field[.]; pub fn roundtrip(value: Export) -> Export { discarded_body }",
            )
            .unwrap();
            let parsed = crate::package_collection::walk(tmp.path()).expect("parse dependency");
            let dep = parsed.packages.get(&parsed.root).unwrap();
            let full = contract_snapshot_via_lower::<FullPipeline>(dep).expect("full contract");
            let prime = contract_snapshot_via_lower::<PrimePipeline>(dep).expect("Prime contract");
            assert_eq!(
                full, prime,
                "both entry routes retain the same declarations"
            );
            full
        };
        let compact = snapshot("pub type { Field[A]: A; }");
        let explicit = snapshot("pub type { Field[A]: A { pub mk; pub get; }; }");
        assert_eq!(compact, explicit);
        assert_eq!(
            crate::sig::contract_digest(&compact),
            crate::sig::contract_digest(&explicit)
        );
        let private = snapshot("pub type { Field[A]: A { mk; get; }; }");
        let scoped = snapshot("pub type { Field[A]: A { pub(fields) mk; pub(fields) get; }; }");
        assert_eq!(
            private, scoped,
            "scoped members stay outside the host contract"
        );
        assert_ne!(
            compact, private,
            "an explicit private body changes the public surface"
        );
    }

    #[test]
    fn contract_projection_lowers_compact_and_explicit_recursive_groups() {
        for (declarations, expected_items, expected_groups, expected_self_recursive) in [
            ("rec { type { Tag: .; }; }", 1, 0, 0),
            ("rec { type Plain = .; }", 1, 0, 0),
            ("rec { type { Node : Node { mk; get; }; }; }", 1, 0, 1),
            (
                "rec { type { Tag: .; }; type { Node : Node { mk; get; }; }; }",
                2,
                0,
                1,
            ),
            (
                "rec { type { Left : Right { mk; get; }; }; type { Right : Left { mk; get; }; }; }",
                1,
                1,
                0,
            ),
        ] {
            let mut module = crate::pass::parser::parse(&format!("mod api; {declarations}"))
                .expect("parse the written projection subject");
            select_contract_declarations(&mut module).expect("select declaration headers");
            let module = PrimePipeline::lower_contract_module(module)
                .expect("lower and partition compact and explicit declaration headers");
            assert_eq!(module.items.len(), expected_items, "{declarations}");
            assert_eq!(
                module
                    .items
                    .iter()
                    .filter(|item| matches!(
                        item,
                        Item::Newtype(newtype) if newtype.rec_span.is_some()
                    ))
                    .count(),
                expected_self_recursive,
                "{declarations}"
            );
            let groups = module
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::TypeRecGroup(group) => Some(group),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(groups.len(), expected_groups, "{declarations}");
            assert!(groups.iter().all(|group| {
                group
                    .members
                    .iter()
                    .all(|member| !matches!(member, crate::ast::TypeRecMember::Labels(..)))
            }));
        }
    }

    #[test]
    fn live_producer_keeps_real_function_headers_without_bodies() {
        fn check<P: Pipeline>() {
            let mut module = crate::pass::parser::parse(
                "mod api; pure fn private_identity[A](value: A) -> A { missing } pub pure fn expose[A][B](left: A, right: B) -> A { (left, right, left) } rec(loop) { pub fn recursive[A](value: A) -> A { missing } }",
            )
            .unwrap();
            normalize_projected_parameter_patterns(&mut module);
            validate_projected_rec_headers(&[(PathBuf::from("api.kio"), module.clone())]).unwrap();
            select_contract_declarations(&mut module).unwrap();
            let lowered = P::lower_contract_module(module).unwrap();
            let defs = lowered
                .items
                .iter()
                .map(|item| {
                    let crate::ast::Item::FnDef(def) = item else {
                        panic!("ordinary and recursive functions retain their declaration category")
                    };
                    let crate::pass::contract::NoBody = def.body;
                    def
                })
                .collect::<Vec<_>>();
            assert_eq!(
                defs.iter().map(|def| def.name.as_str()).collect::<Vec<_>>(),
                ["private_identity", "expose", "recursive"]
            );
            assert_eq!(defs[0].vis, crate::ast::Visibility::Private);
            assert_eq!(defs[0].purity, crate::ast::Purity::Pure);
            assert_eq!(defs[1].purity, crate::ast::Purity::Pure);
            assert_eq!(defs[2].purity, crate::ast::Purity::Impure);
            assert_eq!(defs[1].sig.groups.len(), 3);
            assert_eq!(defs[1].sig.params.len(), 4);
        }
        check::<FullPipeline>();
        check::<PrimePipeline>();
    }

    #[test]
    fn live_contract_observation_is_independent_of_invalid_and_surface_bodies() {
        let cases = [
            "mod api; pub pure fn expose[A](value: A) -> A { value }",
            "mod api; pub pure fn expose[A](value: A) -> A { missing }",
            "mod api; pub pure fn expose[A](value: A) -> A { (value, value, value) }",
        ];
        let mut expected = None;
        for source in cases {
            for result in projected_contracts_for_modules(&[("api.kio", source)]) {
                let contract = result.expect("only declared signatures are checked");
                assert_eq!(contract.items.len(), 1);
                let digest = crate::sig::contract_digest(&contract);
                match &expected {
                    Some(expected) => assert_eq!(&digest, expected),
                    None => expected = Some(digest),
                }
            }
        }
    }

    #[test]
    fn projected_precheck_errors_are_stable_under_module_permutations() {
        fn check<P: Pipeline>(declarations: &str) {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::create_dir(tmp.path().join("src")).unwrap();
            std::fs::write(tmp.path().join("dep.pkg.kio"), "pkg dep; bridge { **; }").unwrap();
            for name in ["a", "z"] {
                std::fs::write(
                    tmp.path().join(format!("src/{name}.kio")),
                    format!("mod {name}; {declarations}"),
                )
                .unwrap();
            }
            let mut parsed = crate::package_collection::walk(tmp.path()).unwrap();
            let dep = parsed.packages.get_mut(&parsed.root).unwrap();
            let first = contract_snapshot_via_lower::<P>(dep).unwrap_err();
            assert_eq!(first.file_path.file_name().unwrap(), "a.kio");
            for _ in 0..4 {
                dep.modules.reverse();
                let next = contract_snapshot_via_lower::<P>(dep).unwrap_err();
                assert_eq!(next.file_path, first.file_path);
                assert_eq!(next.error, first.error);
            }
        }
        check::<PrimePipeline>("pub fn expose(value: _) -> . { () }");
        let malformed_rec = "rec(loop) { \
            pub fn first[A](value: A) -> A { value }; \
            pub fn second[A][B](value: A) -> A { value } }";
        check::<FullPipeline>(malformed_rec);
        check::<PrimePipeline>(malformed_rec);
    }

    fn projected_contract_located_error(module_src: &str) -> LocatedError {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(tmp.path().join("src/api.kio"), module_src).unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect_err("invalid projected signature must be rejected")
    }

    fn projected_contract_error(module_src: &str) -> Error {
        projected_contract_located_error(module_src).error
    }

    fn projected_errors_for_modules(bridge: &str, modules: &[(&str, &str)]) -> [LocatedError; 2] {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            format!("pkg dep;\n\nbridge {{\n{bridge}\n}}\n"),
        )
        .unwrap();
        for (file, source) in modules {
            std::fs::write(tmp.path().join("src").join(file), source).unwrap();
        }
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        [
            contract_snapshot_via_lower::<FullPipeline>(dep)
                .expect_err("full projection must reject the invalid surface package"),
            contract_snapshot_via_lower::<PrimePipeline>(dep)
                .expect_err("prime projection must reject the invalid surface package"),
        ]
    }

    fn projected_contracts_for_modules(
        modules: &[(&str, &str)],
    ) -> [Result<crate::sig::ContractSnapshot, LocatedError>; 2] {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  **;\n}\n",
        )
        .unwrap();
        for (file, source) in modules {
            std::fs::write(tmp.path().join("src").join(file), source).unwrap();
        }
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        [
            contract_snapshot_via_lower::<FullPipeline>(dep),
            contract_snapshot_via_lower::<PrimePipeline>(dep),
        ]
    }

    fn assert_projected_contracts_match(modules: &[(&str, &str)]) {
        let [full, prime] = projected_contracts_for_modules(modules);
        let full = full.expect("full projection accepts the signature surface");
        let prime = prime.expect("Prime projection accepts the signature surface");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
        assert!(
            full.items.values().any(|entry| entry.name.leaf == "expose"),
            "the compared contract must contain the exported API signature"
        );
    }

    #[test]
    fn projected_contract_accepts_host_types_in_pure_function_signatures() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/api.kio"),
            "mod api;
host type String role(str);
pub pure fn identity(value: String) -> String { value }
",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        let full = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect("full projection accepts the pure function signature");
        let prime = contract_snapshot_via_lower::<PrimePipeline>(dep)
            .expect("Prime projection accepts the pure function signature");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
    }

    #[test]
    fn projected_contract_validates_kind_and_arity() {
        let error = projected_contract_error(
            "mod api;
pub type Box[A] = A;
pub fn bad(value: Box[.][ .]) -> . { () }
",
        );
        assert!(
            matches!(error, Error::Type(_)),
            "contract signature must reject an over-applied type: {error:?}"
        );
    }

    #[test]
    fn auxiliary_and_nominal_imports_project_in_both_pipelines() {
        let cases = [
            (
                "literal",
                "mod provider; pub lit zero = 0;",
                "import provider {lit zero}",
            ),
            (
                "operator",
                "mod provider; pub fn add(left: ., right: .) -> . { () } pub op _ + _ { impl add; };",
                "import provider {op _ + _}",
            ),
            (
                "variadic operator",
                "mod provider; pub fn nil() -> . { () } pub fn cons(head: ., tail: .) -> . { () } pub op_var [* *] { foldr cons nil; };",
                "import provider {op_var [* *]}",
            ),
            (
                "compact nominals",
                "mod provider; pub type Choice = { Tag: .; } | { Other: .; };",
                "import provider {type Tag; type Choice}",
            ),
            (
                "ordinary alias",
                "mod provider; pub type { Original: .; }; pub type Tag = Original;",
                "import provider {type Tag}",
            ),
            (
                "macro",
                "mod provider; import __comptime__; pub pure fn identity_impl( _ct: __Comptime__, _source: __Type__, value: __Checked_term__ ) -> __Checked_term__ { value } pub macro identity : [A] A -> A { impl identity_impl; };",
                "import provider {macro identity}",
            ),
        ];
        for (_, provider, import) in cases {
            let api = format!("mod api; {import} pub fn expose[A](value: A) -> A {{ value }}");
            assert_projected_contracts_match(&[
                ("provider.kio", provider),
                ("api.kio", api.as_str()),
            ]);
        }
    }

    #[test]
    fn projected_mixed_import_keeps_ordinary_signature_items() {
        assert_projected_contracts_match(&[
            (
                "provider.kio",
                "mod provider; host type Host; host fn host_id(value: Host) -> Host; pub type Payload = .; pub type { Wrapped : Payload { pub mk; pub get; }; }; pub fn identity(value: Payload) -> Payload { value } pub lit zero = 0;",
            ),
            (
                "api.kio",
                "mod api; import provider {type Host; fn host_id; fn identity; type Payload; type Wrapped; lit zero} pub fn expose(value: Payload) -> Payload { value }",
            ),
        ]);
    }

    #[test]
    fn projected_nominal_import_can_be_shadowed_by_signature_binder() {
        assert_projected_contracts_match(&[
            ("provider.kio", "mod provider; pub type { Tag: .; };"),
            (
                "api.kio",
                "mod api; import provider {type Tag} pub fn expose[Tag](value: Tag) -> Tag { value }",
            ),
        ]);
    }

    #[test]
    fn projected_compact_identity_is_retained_in_unsealed_contract() {
        let [full, prime] = projected_contracts_for_modules(&[
            ("provider.kio", "mod provider; pub type { Tag: .; };"),
            (
                "api.kio",
                "mod api; import provider {type Tag} pub fn expose(value: Tag) -> Tag { value }",
            ),
        ]);
        let full = full.expect("ordinary compact identities belong to the live contract");
        let prime = prime.expect("Prime computes the same compact contract");
        assert_eq!(full, prime);
        assert!(full.items.values().any(|entry| entry.name.leaf == "Tag"));
        assert!(full.items.values().any(|entry| entry.name.leaf == "expose"));
    }

    #[test]
    fn projected_opaque_nominal_does_not_retain_private_compact_payload() {
        let [full, prime] = projected_contracts_for_modules(&[(
            "api.kio",
            "mod api; type { Hidden: .; }; pub type { Token : Hidden { mk; get; }; };",
        )]);
        let full = full.expect("full projection hides an opaque newtype payload");
        let prime = prime.expect("Prime projection hides an opaque newtype payload");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
        assert!(
            full.items.values().any(|entry| {
                entry.name.leaf == "Token"
                    && matches!(
                        entry.kind,
                        crate::sig::ContractKind::Newtype {
                            surface: crate::sig::PublicNewtypeSurface::Opaque,
                            ..
                        }
                    )
            }),
            "the public nominal identity remains in the contract"
        );
        assert!(
            full.items.values().all(|entry| entry.name.leaf != "Hidden"),
            "the private compact payload must not enter the contract"
        );
    }

    #[test]
    fn projected_opaque_newtype_recomputes_its_recursive_group_partition() {
        let [full, prime] = projected_contracts_for_modules(&[(
            "api.kio",
            "mod api; rec { pub type { Public : Private { mk; get; }; }; type { Private : Public { mk; get; }; }; }",
        )]);
        let full = full.expect("full projection repartitions the now-acyclic group");
        let prime = prime.expect("Prime projection repartitions the now-acyclic group");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
        assert_eq!(full.items.len(), 1, "only the public opaque entry survives");
        assert!(full.items.values().any(|entry| {
            entry.name.leaf == "Public"
                && matches!(
                    entry.kind,
                    crate::sig::ContractKind::Newtype {
                        surface: crate::sig::PublicNewtypeSurface::Opaque,
                        ..
                    }
                )
        }));
    }

    #[test]
    fn projected_opaque_singleton_newtype_drops_redundant_recursion() {
        let [full, prime] = projected_contracts_for_modules(&[(
            "api.kio",
            "mod api; pub rec type { Loop : Loop { mk; get; }; };",
        )]);
        let full = full.expect("full projection drops the now-redundant singleton marker");
        let prime = prime.expect("Prime projection drops the now-redundant singleton marker");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
        assert_eq!(full.items.len(), 1);
        assert!(full.items.values().any(|entry| entry.name.leaf == "Loop"));
    }

    #[test]
    fn projected_auxiliary_import_validation_precedes_filtering() {
        let cases = [
            (
                "missing",
                vec![(
                    "api.kio",
                    "mod api; import missing {fn absent} pub fn expose() -> . { () }",
                )],
            ),
            (
                "private",
                vec![
                    ("provider.kio", "mod provider; lit hidden = 0;"),
                    (
                        "api.kio",
                        "mod api; import provider {fn hidden} pub fn expose() -> . { () }",
                    ),
                ],
            ),
            (
                "cycle",
                vec![
                    (
                        "a.kio",
                        "mod a; import b {fn b_marker} pub lit a_marker = 0; pub fn expose() -> . { () }",
                    ),
                    (
                        "b.kio",
                        "mod b; import a {fn a_marker} pub lit b_marker = 0;",
                    ),
                ],
            ),
        ];
        for (name, modules) in cases {
            for result in projected_contracts_for_modules(&modules) {
                let error = result.expect_err("the original written import graph is invalid");
                assert!(matches!(error.error, Error::Import(_)), "{name}: {error:?}");
            }
        }
    }

    #[test]
    fn projected_contract_validates_recursive_headers() {
        let error = projected_contract_error(
            "mod api;
rec(loop) {
pub fn left[A](value: A) -> A { recur right[A](value) };
pub fn right[A][ B](value: A) -> A { recur left[A](value) }
}
",
        );
        assert!(
            matches!(error, Error::Parse(_)),
            "contract projection must apply ordinary rec-header validation: {error:?}"
        );
    }

    #[test]
    fn projected_independent_header_errors_are_deterministic() {
        let source = "mod api;
rec(loop) {
pub fn same[*F](value: .) -> . { value };
pub fn same[A][ B](value: .) -> . { value }
}
";
        let first = projected_contract_error(source);
        assert!(
            matches!(first, Error::Parse(_) | Error::NameRes(_) | Error::Type(_)),
            "an independent header defect must be reported: {first:?}"
        );
        for _ in 0..3 {
            assert_eq!(projected_contract_error(source), first);
        }
    }

    #[test]
    fn projected_rec_header_rejects_higher_kinded_parameter() {
        let error = projected_contract_error(
            "mod api;
rec(loop) {
pub fn later[*F](value: .) -> . { value }
}
",
        );
        let diagnostic = error.diagnostic();
        assert!(
            matches!(error, Error::Type(_))
                && diagnostic.message.contains("`rec(loop)` can only pack"),
            "recursive headers reject non-kind-* binders: {error:?}"
        );
    }

    #[test]
    fn projected_contract_rejects_forward_type_reference() {
        let error = projected_contract_error(
            "mod api;
pub fn expose(value: Hidden) -> Hidden { value }
pub type Hidden = .;
",
        );
        assert!(
            matches!(error, Error::NameRes(_)),
            "signature types obey declaration order: {error:?}"
        );
    }

    #[test]
    fn projected_contract_rejects_missing_import() {
        let error = projected_contract_error(
            "mod api;
import absent {type Missing}
pub fn expose() { () }
",
        );
        assert!(
            matches!(error, Error::Import(_)),
            "missing imports remain visible during projection: {error:?}"
        );
    }

    #[test]
    fn projected_contract_rejects_duplicate_declaration() {
        let error = projected_contract_error(
            "mod api;
type Duplicate = .;
type Duplicate = .;
pub fn expose() { () }
",
        );
        assert!(
            matches!(error, Error::NameRes(_)),
            "duplicate declarations remain invalid in projected signatures: {error:?}"
        );
    }

    #[test]
    fn projected_contract_rejects_import_cycle() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  a;\n}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/a.kio"),
            "mod a;
import b as b;
pub fn expose() { () }
",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/b.kio"),
            "mod b;
import a as a;
pub type Present = .;
",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        let error = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect_err("the projected dependency must reject its value-import cycle")
            .error;
        assert!(
            matches!(error, Error::Import(_)),
            "value-import cycles remain invalid during projection: {error:?}"
        );
    }

    #[test]
    fn projected_patterns_accept_host_types_in_pure_function_signatures() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/api.kio"),
            "mod api;
host type String role(str);
pub pure fn bad((text: String, _: .)) -> . { () }
",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");

        let full = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect("full projection accepts the host-typed pattern");
        let prime = contract_snapshot_via_lower::<PrimePipeline>(dep)
            .expect("Prime projection accepts the host-typed pattern");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
    }

    #[test]
    fn projected_rec_pattern_headers_match_full_and_prime_pipelines() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(
            tmp.path().join("src/api.kio"),
            "mod api;
rec(loop) { pub fn first[A]((value: A, _: A)) -> A { value } }
",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        let full = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect("full projection accepts the annotated rec pattern");
        let prime = contract_snapshot_via_lower::<PrimePipeline>(dep)
            .expect("prime projection accepts the annotated rec pattern");
        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime)
        );
    }

    #[test]
    fn projected_contract_rejects_wrong_alias_arity() {
        let error = projected_contract_error(
            "mod api;
type Box[A] = A;
pub fn expose(value: Box[.][ .]) { () }
",
        );
        assert!(
            matches!(error, Error::Type(_)),
            "projected signatures retain ordinary arity checking: {error:?}"
        );
    }

    #[test]
    fn projected_contract_rejects_private_reachable_type() {
        let source = "mod api;
type Hidden = .;
pub fn expose(value: Hidden) -> Hidden { value }
";
        let located = projected_contract_located_error(source);
        let Error::Type(error) = &located.error else {
            panic!(
                "a private reachable type must fail declaration-signature visibility: {:?}",
                located.error
            );
        };
        assert_eq!(
            error.message,
            "type alias `Hidden` must be at least as visible as function `expose`"
        );
        assert_eq!(
            error.help(),
            Some("give type alias `Hidden` visibility equal to or wider than function `expose`")
        );
        let hidden_start = source.find("value: Hidden").expect("parameter type") as u32 + 7;
        assert_eq!(
            error.span,
            crate::span::Span::new(hidden_start, hidden_start + 6)
        );
        assert_eq!(located.file_path.file_name().unwrap(), "api.kio");
        assert_eq!(
            &source[error.span.start as usize..error.span.end as usize],
            "Hidden"
        );
    }

    #[test]
    fn projected_contract_binders_ignore_same_named_private_nominal() {
        let snapshot = |module_src: &str| {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::create_dir(tmp.path().join("src")).unwrap();
            std::fs::write(
                tmp.path().join("dep.pkg.kio"),
                "pkg dep;\n\nbridge {\n  api;\n}\n",
            )
            .unwrap();
            std::fs::write(tmp.path().join("src/api.kio"), module_src).unwrap();
            let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
            let dep = parsed.packages.get(&parsed.root).expect("root package");
            contract_snapshot_via_lower::<FullPipeline>(dep).expect("valid projected contract")
        };
        let before = snapshot(
            "mod api;
pub fn id[A](value: A) -> A { value }
pub type Identity[A] = A;
",
        );
        let after = snapshot(
            "mod api;
pub fn id[A](value: A) -> A { value }
pub type Identity[A] = A;
type A = .;
",
        );
        assert_eq!(
            crate::sig::contract_digest(&before),
            crate::sig::contract_digest(&after),
            "an unrelated private nominal cannot capture written contract binders"
        );
    }

    #[test]
    fn unbridged_type_closure_points_to_referring_signature() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        std::fs::write(
            tmp.path().join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        let api_source = "mod api;
import types {type Hidden}
pub fn expose(value: Hidden) -> Hidden { value }
";
        std::fs::write(tmp.path().join("src/api.kio"), api_source).unwrap();
        std::fs::write(
            tmp.path().join("src/types.kio"),
            "mod types;
pub type Hidden = .;
",
        )
        .unwrap();
        let parsed = crate::package_collection::walk(tmp.path()).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        let located = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect_err("unbridged reachable type must be rejected");
        let (span, _) = located.error.diag();
        assert!(matches!(located.error, Error::Bridge(_)));
        assert_eq!(located.file_path.file_name().unwrap(), "api.kio");
        assert_eq!(
            &api_source[span.start as usize..span.end as usize],
            "Hidden"
        );
    }

    /// An unsealed dependency whose function bodies and parameter spellings use
    /// surface forms must yield the
    /// **identical** contract digest on `kio` (FullPipeline) and `kio-prime`
    /// (PrimePipeline). The contract is the signature surface, so bodies
    /// never enter it.
    #[test]
    fn surface_fn_dep_contract_is_identical_across_pipelines() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        // `api` exports a `pub fn` whose body is a surface `if`/`else` — the
        // exact shape `kio-prime`'s lowering rejects in a full compile.
        std::fs::write(
            root.join("src/api.kio"),
            "mod api;
host type Bool role(bool);
host type I32 role(i32);
pub fn pick(b: Bool, x: I32, y: I32) -> I32 { if (b) { x } else { y } }
pub fn first[A][B]((value: A, _: B)) -> A { value }
",
        )
        .unwrap();

        let parsed = crate::package_collection::walk(root).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");

        // The OLD path computed the contract via a full kio-prime *compile*
        // (`compile_workspace_at_buffered(prime_only = true)`), which forces
        // and rejects the surface `if`/`else` body.
        let mut buf = String::new();
        assert!(
            compile_workspace_at_buffered(root, true, false, &mut buf).is_err(),
            "a full kio-prime compile rejects the surface body: {buf}"
        );

        // The fix computes the contract from signatures only, so it succeeds
        // identically on both pipelines.
        let full = contract_snapshot_via_lower::<FullPipeline>(dep)
            .expect("kio (FullPipeline) computes the contract from signatures");
        let prime = contract_snapshot_via_lower::<PrimePipeline>(dep)
            .expect("kio-prime (PrimePipeline) computes the same contract");

        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime),
            "the unsealed contract digest must be identical across kio and kio-prime"
        );
        // The exported fn signature is actually captured (not an empty
        // contract that would trivially match).
        assert!(
            full.items.values().any(|e| e.name.leaf == "pick")
                && full.items.values().any(|e| e.name.leaf == "first"),
            "the contract carries both exported signatures: {:?}",
            full.items.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn contract_snapshot_rejects_distinct_origins_for_one_signature_name() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  first;\n  second;\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(root.join("src/first.kio"), "mod first; pub type T = .;\n").unwrap();
        std::fs::write(root.join("src/second.kio"), "mod second; pub type T = .;\n").unwrap();
        std::fs::write(
            root.join("src/api.kio"),
            "mod api;\nimport first {type T}\nimport second {type T}\npub fn expose(value: T) -> T { value }\n",
        )
        .unwrap();

        let parsed = crate::package_collection::walk(root).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        for result in [
            contract_snapshot_via_lower::<FullPipeline>(dep),
            contract_snapshot_via_lower::<PrimePipeline>(dep),
        ] {
            let err = result.expect_err("a contract name must have one source identity");
            assert!(
                matches!(err.error, crate::error::Error::NameRes(_)),
                "got: {:?}",
                err.error
            );
        }
    }

    #[test]
    fn contract_snapshot_validates_consumed_surface_registry_origins() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  first;\n  second;\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(root.join("src/first.kio"), "mod first; pub lit pick = 1;\n").unwrap();
        std::fs::write(
            root.join("src/second.kio"),
            "mod second; pub lit pick = 2;\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/api.kio"),
            "mod api;\nimport first {lit pick}\nimport second {lit pick}\npub fn expose() -> . { () }\n",
        )
        .unwrap();

        let parsed = crate::package_collection::walk(root).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        for error in [
            contract_snapshot_via_lower::<FullPipeline>(dep)
                .expect_err("full projection must validate source before stripping literals"),
            contract_snapshot_via_lower::<PrimePipeline>(dep)
                .expect_err("prime projection must validate source before stripping literals"),
        ] {
            assert!(
                matches!(error.error, crate::error::Error::NameRes(_)),
                "got: {:?}",
                error.error
            );
        }
    }

    #[test]
    fn projected_macro_origins_match_across_pipelines_and_import_orders() {
        let macro_def =
            "pub macro same : [Source] Source -> [Target] Target { impl implementation; };";
        for (first_item, first_selector, second_item) in [
            (macro_def, "macro same", macro_def),
            ("pub fn same() -> . { () }", "fn same", macro_def),
        ] {
            for api in [
                format!(
                    "mod api; import first {{{first_selector}}} import second {{macro same}} pub fn expose() -> . {{ () }}"
                ),
                format!(
                    "mod api; import second {{macro same}} import first {{{first_selector}}} pub fn expose() -> . {{ () }}"
                ),
            ] {
                for error in projected_errors_for_modules(
                    "  api;",
                    &[
                        ("first.kio", &format!("mod first; {first_item}")),
                        ("second.kio", &format!("mod second; {second_item}")),
                        ("api.kio", &api),
                    ],
                ) {
                    assert!(
                        matches!(error.error, Error::NameRes(_))
                            && error.error.diagnostic().message.contains("binding `same`"),
                        "got: {:?}",
                        error.error
                    );
                }
            }
        }
    }

    #[test]
    fn projected_nominal_collisions_match_across_pipelines_and_orders() {
        for api in [
            "mod api; import labels {type Item} import types {type Item} pub fn expose() -> . { () }",
            "mod api; import types {type Item} import labels {type Item} pub fn expose() -> . { () }",
        ] {
            for error in projected_errors_for_modules(
                "  api;",
                &[
                    ("labels.kio", "mod labels; pub type { Item: .; };"),
                    ("types.kio", "mod types; pub type Item = .;"),
                    ("api.kio", api),
                ],
            ) {
                assert!(
                    matches!(error.error, Error::NameRes(_))
                        && error.error.diagnostic().message.contains("binding `Item`"),
                    "got: {:?}",
                    error.error
                );
            }
        }

        for api in [
            "mod api; pub type Item = .; pub type { Item: .; };",
            "mod api; pub type { Item: .; }; pub type Item = .;",
        ] {
            for error in projected_errors_for_modules("  api;", &[("api.kio", api)]) {
                assert!(
                    matches!(error.error, Error::NameRes(_))
                        && error
                            .error
                            .diagnostic()
                            .message
                            .contains("duplicate top-level declaration `Item`"),
                    "got: {:?}",
                    error.error
                );
            }
        }
    }

    #[test]
    fn projected_import_failures_with_consumed_declarations_in_both_pipelines() {
        let macro_def =
            "pub macro same : [Source] Source -> [Target] Target { impl implementation; };";
        for error in projected_errors_for_modules(
            "  api;",
            &[
                ("first.kio", &format!("mod first; {macro_def}")),
                ("second.kio", &format!("mod second; {macro_def}")),
                (
                    "api.kio",
                    "mod api; import first as first; import second as second; import missing {fn absent} pub fn expose() -> . { () }",
                ),
            ],
        ) {
            assert!(
                matches!(error.error, Error::Import(_)),
                "got: {:?}",
                error.error
            );
        }
    }

    #[test]
    fn projected_import_cycles_with_consumed_declarations_in_both_pipelines() {
        let macro_def =
            "pub macro same : [Source] Source -> [Target] Target { impl implementation; };";
        for error in projected_errors_for_modules(
            "  api;",
            &[
                ("first.kio", &format!("mod first; {macro_def}")),
                ("second.kio", &format!("mod second; {macro_def}")),
                (
                    "api.kio",
                    "mod api; import cycle as cycle; import first as first; import second as second; pub fn expose() -> . { () }",
                ),
                ("cycle.kio", "mod cycle; import api as api;"),
            ],
        ) {
            assert!(
                matches!(error.error, Error::Import(_)),
                "got: {:?}",
                error.error
            );
        }
    }

    /// The strip lifts `rec`-group members into the contract (their
    /// signatures are real exports) while dropping surface-only auxiliary
    /// declarations, and a `rec` body using surface forms is still handled
    /// identically across both pipelines.
    #[test]
    fn rec_group_members_reach_contract_identically() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("src")).unwrap();
        let root = tmp.path();
        std::fs::write(
            root.join("dep.pkg.kio"),
            "pkg dep;\n\nbridge {\n  api;\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("src/api.kio"),
            "mod api;
host type I32 role(i32);
rec(loop) {
pub fn ping(n: I32) -> I32 { recur pong(n) };
pub fn pong(n: I32) -> I32 { recur ping(n) }
}
",
        )
        .unwrap();

        let parsed = crate::package_collection::walk(root).expect("walk dep package");
        let dep = parsed.packages.get(&parsed.root).expect("root package");
        let full = contract_snapshot_via_lower::<FullPipeline>(dep).expect("kio contract");
        let prime = contract_snapshot_via_lower::<PrimePipeline>(dep).expect("kio-prime contract");

        assert_eq!(
            crate::sig::contract_digest(&full),
            crate::sig::contract_digest(&prime),
            "rec-group member signatures digest identically across pipelines"
        );
        assert!(
            full.items.values().any(|e| e.name.leaf == "ping")
                && full.items.values().any(|e| e.name.leaf == "pong"),
            "both rec-group members reach the contract surface"
        );
    }
}
