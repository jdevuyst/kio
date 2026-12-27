//! Implementation of `kio build`.
//!
//! Output preflight spans all selected packages so no target can erase another
//! target's output or a known compiler input before a later package is checked.
//! It retains the ordinary source inventory and parsed root manifest, while
//! module parsing and checking stay inside the scheduled package fan-out.
//! Backend dispatch reuses that manifest and selection for fresh and cached
//! output, keeping the checked paths tied to the actual output configuration.

// `maybe_par_iter!` / `maybe_into_par_iter!` (`src/par.rs`) leave the
// trailing `.map(…)` to resolve `ParallelIterator` at the call site,
// so the prelude is imported here under `parallel`; with the feature
// off the sequential arm needs no import and rayon is absent.
use crate::cmd::package_fanout::CapturedOutput;
use crate::path_display::DisplayPath;
#[cfg(feature = "parallel")]
use rayon::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::ast::{BuildBlock, TargetBlock};
use crate::backends;
use crate::backends::kio_prime;
use crate::build_target::BuildTarget;
use crate::cache::keys::{
    ArtifactInputFingerprint, ArtifactTargetProfileFingerprint, CacheTarget, EmitInputFingerprint,
    EmitTargetProfileFingerprint,
};
use crate::cmd::build_timing;
use crate::cmd::check;
use crate::cmd::compilation_warnings::{NativeNamingIssue, NativeNamingWarning, WarningPolicy};
use crate::codes::ProblemCode;
use crate::exit_code::ExitCode;
use crate::pass::resolve::Package;

mod native_package;
mod output_guard;

use native_package::NativeNames;

#[cfg(test)]
mod cache_work_counters {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub(super) struct Counts {
        pub(super) artifact_keys: usize,
        pub(super) artifact_renders: usize,
        pub(super) prime_emit_serializations: usize,
        pub(super) prime_emit_keys: usize,
    }

    thread_local! {
        static COUNTS: Cell<Counts> = const { Cell::new(Counts {
            artifact_keys: 0,
            artifact_renders: 0,
            prime_emit_serializations: 0,
            prime_emit_keys: 0,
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

    pub(super) fn record_artifact_key() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.artifact_keys += 1;
            cell.set(counts);
        });
    }

    pub(super) fn record_artifact_render() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.artifact_renders += 1;
            cell.set(counts);
        });
    }

    pub(super) fn record_prime_emit_serialization() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.prime_emit_serializations += 1;
            cell.set(counts);
        });
    }

    pub(super) fn record_prime_emit_key() {
        COUNTS.with(|cell| {
            let mut counts = cell.get();
            counts.prime_emit_keys += 1;
            cell.set(counts);
        });
    }
}

const HELP_TEMPLATE: &str =
    "Usage: kio build [--check] [--ignore-warning KEYWORD]... [--package NAME]... [--skip-unsupported-targets] [TARGET]...

Transpile package(s) to one or more compilation targets.
A rebuild replaces everything in each selected output directory, including edits.

Phase 1 runs the same checks as the `check` command. Phase 2 reads the
`build { ... }` block from each package's <name>.pkg.kio and
dispatches to the backend(s). With no target names, every
target block in the build block is built; the
`--skip-unsupported-targets` flag tunes that default mode.

Packages are discovered in the current directory's subtree. Selectors
name packages and targets exactly; they are not paths or backend groups.
Each requested target must occur in at least one selected package.
Packages with no matching target are skipped. Package options may appear
between target names; all selectors apply to the whole invocation.
Use -- before a target name beginning with a hyphen.

Options:
  --check         Compare selected outputs without writing them. Report missing,
                  changed and extra files. Exit 41 if they differ.
  --package NAME  Select a discovered package by name; repeatable.
  --pkg NAME      Alias for --package.
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  --skip-unsupported-targets
                   Treat targets in the build block whose backend this
                   build of kio doesn't recognize as no-ops (warn on
                   stderr, exit 0 if every target that did run
                   succeeded). Only applies to implicit selection (no
                   target names); explicit names whose backend
                   is unsupported still error.
  -h, --help       Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 2 for invalid
options or a missing package name after --package. Source errors return
11–16 and bridge errors return 20. A missing package file or build block,
unknown or ambiguous package, unknown target, invalid setting, code
generation failure or runtime audit failure returns 40. With --check,
missing, changed or extra output files return 41. I/O and internal
errors return 1.

See {base}/specs/cli.md#kio-build for full command behavior.";

const CLEAN_HELP: &str = "Usage: kio clean build [--dry-run] [--package NAME]... [TARGET]...

Remove generated code for the selected targets. Select packages and targets
as for `kio build`. With no selectors, clean all discovered targets.
A nonempty directory must belong to this package and target. Everything in
that directory, including edits and extra files, will be removed.

Options:
  --dry-run       Show what would be removed without changing files.
  --package NAME  Select a package by name. Repeat for more packages.
  --pkg NAME      Alias for --package.
  -h, --help      Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 2 for invalid
usage, 40 for a selection, ownership or output error and 1 for an internal error.

See {base}/specs/cli.md#kio-clean-build for full command behavior.";

use crate::output_layout::Operation;

#[derive(Default)]
struct BuildOptions {
    help: bool,
    warnings: WarningPolicy,
    skip_unsupported: bool,
    operation: Operation,
    index: Option<super::output_check::Index>,
    targets: Vec<String>,
    packages: Vec<String>,
}

pub(crate) fn is_value_option(arg: &str) -> bool {
    matches!(arg, "--package" | "--pkg" | "--ignore-warning")
}

fn parse_options(args: &[String], operation: Operation) -> Result<BuildOptions, String> {
    let cleaning = matches!(operation, Operation::Clean { .. });
    let mut options = BuildOptions {
        operation,
        ..Default::default()
    };
    let mut args = args.iter();
    let mut ended = false;
    while let Some(arg) = args.next() {
        if !ended {
            match arg.as_str() {
                "-h" | "--help" => {
                    options.help = true;
                    return Ok(options);
                }
                "--" => {
                    ended = true;
                    continue;
                }
                "--dry-run" if cleaning => {
                    options.operation = Operation::Clean { dry_run: true };
                    continue;
                }
                "--ignore-warning" if !cleaning => {
                    options.warnings.ignore(args.next().map(String::as_str))?;
                    continue;
                }
                "--check" if !cleaning => {
                    options.operation = Operation::Compare;
                    continue;
                }
                "--skip-unsupported-targets" if !cleaning => {
                    options.skip_unsupported = true;
                    continue;
                }
                _ => {}
            }
            let (option, inline) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(k, v)| (k, Some(v)));
            if matches!(option, "--package" | "--pkg") {
                let value = inline
                    .or_else(|| args.next().map(String::as_str))
                    .ok_or_else(|| format!("option `{option}` requires a name"))?;
                options.packages.push(value.to_owned());
                continue;
            }
            if arg.starts_with('-') {
                return Err(format!(
                    "unknown flag for `kio {}`: {}",
                    if cleaning { "clean build" } else { "build" },
                    arg.escape_debug()
                ));
            }
        }
        options.targets.push(arg.to_owned());
    }
    Ok(options)
}

pub fn run(args: &[String], prime_only: bool) -> ExitCode {
    execute(args, prime_only, Operation::Build)
}

pub(super) fn run_clean(args: &[String], prime_only: bool) -> ExitCode {
    execute(args, prime_only, Operation::Clean { dry_run: false })
}

fn execute(args: &[String], prime_only: bool, operation: Operation) -> ExitCode {
    let build_total_start = Instant::now();
    let options = match parse_options(args, operation) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::Usage;
        }
    };
    if options.help {
        crate::help::print(
            if matches!(operation, Operation::Clean { .. }) {
                CLEAN_HELP
            } else {
                HELP_TEMPLATE
            },
            prime_only,
        );
        return ExitCode::Success;
    }
    if options.operation != Operation::Build {
        crate::cache::policy::disable_for_process();
    }
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };

    let (package_dirs, others) = match resolve_package_dirs(&cwd, &options.packages) {
        Ok(dirs) => dirs,
        Err(code) => return code,
    };

    run_packages(
        package_dirs,
        &others,
        options,
        prime_only,
        build_total_start,
    )
}

#[cfg(feature = "surface")]
pub(crate) fn check_staged(package: &Path, index: super::output_check::Index) -> ExitCode {
    run_packages(
        vec![package.to_path_buf()],
        &[],
        BuildOptions {
            operation: Operation::Compare,
            index: Some(index),
            ..Default::default()
        },
        false,
        Instant::now(),
    )
}

fn run_packages(
    package_dirs: Vec<PathBuf>,
    others: &[PathBuf],
    options: BuildOptions,
    prime_only: bool,
    build_total_start: Instant,
) -> ExitCode {
    let target_ids = &options.targets;
    // Every output must be checked before any package starts emission. Only
    // paths and manifests cross this barrier; scheduled source parsing stays lazy.
    let plans: std::collections::BTreeMap<_, _> = crate::maybe_par_iter!(&package_dirs)
        .map(|dir| (dir.clone(), output_guard::prepare(dir, target_ids)))
        .collect();
    // A malformed manifest cannot establish whether a requested target
    // exists. A clean must reject the whole selection before any removal.
    let selection = output_guard::validate_target_names(&plans, target_ids);
    if (selection.is_err() || matches!(options.operation, Operation::Clean { .. }))
        && let Some(output_guard::PackagePlan::Failed { code, stderr, .. }) = plans
            .values()
            .find(|plan| matches!(plan, output_guard::PackagePlan::Failed { .. }))
    {
        eprint!("{stderr}");
        return *code;
    }
    if let Err(message) = selection {
        eprintln!("error: {message}");
        return ExitCode::Build;
    }
    let output_guard = match output_guard::validate(&plans).and_then(|mut guard| {
        if options.operation != Operation::Compare {
            output_guard::protect_others(&mut guard, others)?;
        }
        if options.operation == Operation::Build {
            guard = guard.admit()?;
            guard.check_ownership()?;
        }
        Ok(guard)
    }) {
        Ok(guard) => guard,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::Build;
        }
    };

    if let Operation::Clean { dry_run } = options.operation {
        // A build can report an unsupported target during dispatch. A clean
        // must reject the whole selection before removing anything.
        return match output_guard::describe_outputs(&plans)
            .and_then(|_| output_guard.clean(dry_run))
        {
            Ok(()) => ExitCode::Success,
            Err(message) => {
                eprintln!("error: {message}");
                ExitCode::Build
            }
        };
    }
    crate::cmd::package_fanout::run(
        &package_dirs,
        "kio build",
        |pkg_dir, cap| {
            let plan = plans
                .get(pkg_dir)
                .expect("every selected package has a plan");
            let output_guard::PackagePlan::Ready { inputs, selected } = plan else {
                let output_guard::PackagePlan::Failed { code, stderr, .. } = plan else {
                    unreachable!()
                };
                cap.stderr.push_str(stderr);
                return *code;
            };
            if !target_ids.is_empty() && selected.is_empty() {
                return ExitCode::Success;
            }
            build_one_package(
                inputs,
                selected,
                &output_guard,
                &options,
                prime_only,
                build_total_start,
                cap,
            )
        },
        |acc, next| match (acc, next) {
            (ExitCode::Success, _) => next,
            (ExitCode::WarningsDenied, code) if code != ExitCode::Success => code,
            (ExitCode::BuildDiff, _) => super::output_check::combine(acc, next),
            _ => acc,
        },
    )
}

/// Resolve names against the same discovery domain as an unfiltered build.
fn resolve_package_dirs(
    cwd: &Path,
    selectors: &[String],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), ExitCode> {
    let roots = match crate::package_collection::discover_package_roots(cwd) {
        Ok(roots) => roots,
        Err(crate::package_collection::WalkError::MultiplePackageFiles { root, paths }) => {
            eprintln!(
                "error: multiple `*.pkg.kio` files at the package root {}; expected exactly one per package directory",
                DisplayPath(&root)
            );
            for p in paths {
                eprintln!("  {}", DisplayPath(&p));
            }
            return Err(ExitCode::Build);
        }
        Err(e) => {
            eprintln!(
                "error: walking source tree: {}",
                e.into_located().error.diag().1
            );
            return Err(ExitCode::Internal);
        }
    };
    if roots.is_empty() && selectors.is_empty() {
        eprintln!(
            "error: no `<name>.pkg.kio` in {} or its subdirectories — `kio build` requires a package file at a package root; run `kio init` to scaffold one (see {})",
            DisplayPath(cwd),
            crate::documentation_help("{base}/specs/package.md#package-file")
        );
        return Err(ExitCode::Build);
    }
    if selectors.is_empty() {
        return Ok((roots.into_iter().map(|r| r.dir).collect(), Vec::new()));
    }

    let mut dirs = Vec::with_capacity(selectors.len());
    let mut seen = std::collections::HashSet::new();
    for sel in selectors {
        if !seen.insert(sel) {
            continue;
        }
        let matches: Vec<_> = roots.iter().filter(|root| root.name == *sel).collect();
        match matches.as_slice() {
            [] => {
                eprintln!(
                    "error: unknown package name `{}` in {} or its subdirectories",
                    sel.escape_debug(),
                    DisplayPath(cwd)
                );
                return Err(ExitCode::Build);
            }
            [root] => dirs.push(root.dir.clone()),
            _ => {
                eprintln!(
                    "error: ambiguous package name `{}`; matching package files:",
                    sel.escape_debug()
                );
                for root in matches {
                    eprintln!("  {}", DisplayPath(&root.package_file));
                }
                eprintln!(
                    "help: run `kio build` from a directory containing only the intended package with this name"
                );
                return Err(ExitCode::Build);
            }
        }
    }
    let others = roots
        .into_iter()
        .map(|r| r.dir)
        .filter(|dir| !dirs.contains(dir))
        .collect();
    Ok((dirs, others))
}

/// Configuration facts for the selected build targets, not evidence of emission.
#[derive(Debug, serde::Serialize)]
pub(super) struct PlannedOutput {
    package_root: PathBuf,
    target: String,
    backend: String,
    baseline: Option<&'static str>,
    output_dir: PathBuf,
    /// Only the two typed-sidecar backends use this internal inventory.
    namespace: Option<String>,
}

pub(super) fn selected_output_plan(
    cwd: &Path,
    target_name: &str,
) -> Result<Vec<PlannedOutput>, ExitCode> {
    let (package_dirs, _) = resolve_package_dirs(cwd, &[])?;
    let names = vec![target_name.to_owned()];
    let plans: std::collections::BTreeMap<_, _> = package_dirs
        .into_iter()
        .map(|dir| {
            let plan = output_guard::prepare(&dir, &names);
            (dir, plan)
        })
        .collect();
    for plan in plans.values() {
        if let output_guard::PackagePlan::Failed { code, stderr, .. } = plan {
            eprint!("{stderr}");
            return Err(*code);
        }
    }
    output_guard::validate_target_names(&plans, &names)
        .and_then(|()| output_guard::validate(&plans))
        .and_then(|_| output_guard::describe_outputs(&plans))
        .map_err(|message| {
            eprintln!("error: {message}");
            ExitCode::Build
        })
}

fn package_marker(pkg_dir: &Path, cap: &mut CapturedOutput) -> Result<PathBuf, ExitCode> {
    match find_package_file(pkg_dir) {
        Ok(path) => Ok(path),
        Err(PackageFileError::Missing) => {
            cap_errln!(
                cap,
                "error: no `<name>.pkg.kio` in {} — `kio build` requires a package file at the package root; run `kio init` to scaffold one (see {})",
                DisplayPath(pkg_dir),
                crate::documentation_help("{base}/specs/package.md#package-file")
            );
            Err(ExitCode::Build)
        }
        Err(PackageFileError::Multiple(paths)) => {
            cap_errln!(
                cap,
                "error: multiple `*.pkg.kio` files at the package root; expected exactly one"
            );
            for path in paths {
                cap_errln!(cap, "  {}", DisplayPath(&path));
            }
            Err(ExitCode::Build)
        }
        Err(PackageFileError::Io(error)) => {
            cap_errln!(cap, "error: walking source tree: {error}");
            Err(ExitCode::Internal)
        }
    }
}

fn build_one_package(
    inputs: &crate::package_collection::PreparedBuildInputs,
    selected_indices: &[usize],
    output_guard: &output_guard::OutputGuard,
    options: &BuildOptions,
    prime_only: bool,
    build_total_start: Instant,
    cap: &mut CapturedOutput,
) -> ExitCode {
    let pkg_dir = &inputs.root;
    let policy = &options.warnings;

    // Dependencies are materialized at `kio dep fetch`/`update` and committed,
    // so the build consumes their re-rooted `.kio` modules as ordinary source
    // — it does not re-materialize on every build.

    // Phase 1: typecheck. Reuses the full `kio check` pipeline so a
    // package that doesn't typecheck never produces build output. The
    // returned workspace is at the `Prime` phase: macro-position
    // elaborations (`into` / `onto` / `match`) are already
    // substituted into the AST, so the backend can emit the strict
    // Kio'-shaped tree without consulting a side table.
    //
    // `skip_ok = false`: `kio build` consumes every package's typed
    // form for codegen, so it never skips re-typechecking via the
    // package-check cache.
    let typecheck_start = Instant::now();
    let mut workspace = match check::compile_prepared_build_buffered(
        inputs,
        prime_only,
        policy.source_selection(),
        &mut cap.stderr,
    ) {
        Ok(w) => w,
        Err(code) => return code,
    };
    workspace
        .operational_warnings
        .write_cache_diagnostics(&mut cap.stderr, policy);
    workspace.write_source_warnings(&mut cap.stderr, policy);
    let typecheck_ms = build_timing::elapsed_ms(typecheck_start);

    // Scope the build to the bridge: emit and the host interface are the
    // contract surface (the bridge-reachable closure), not every module
    // that happens to be on disk. A dependency materializes its whole
    // tree, but modules the consumer's bridge never reaches (a library's
    // demo `main`, unused helpers) must not contribute emitted code or
    // host requirements — otherwise their out-of-contract host calls
    // surface as missing host items on the static backends. Done once
    // here, before the enriched-IR cache and the shared routed package,
    // so every target and both caches see the pruned set. `kio check`
    // (above) still type-checks every module; only `kio build` prunes.
    if let Some(root) = workspace.root_package.as_mut() {
        root.prune_to_bridge_reachable();
    }

    let root_pkg = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");

    // Reuse the manifest and target indices whose outputs passed preflight.
    let build_block = inputs
        .manifest
        .package_file
        .build
        .as_ref()
        .expect("preflight selected a build block");
    let selected: Vec<&TargetBlock> = selected_indices
        .iter()
        .map(|&index| &build_block.targets[index])
        .collect();

    // Share one exact sealed prefix across signature-consuming targets and
    // the advisory. A target still validates its draft at its usual point.
    let prepared_build_signature = prepare_signature_for_selected_targets(
        root_pkg.package(),
        pkg_dir,
        &selected,
        TargetIo::Disk,
    );

    let advisory = if let Some(prepared) = &prepared_build_signature {
        crate::cmd::sig::unrecorded_breaking_for_existing(
            root_pkg.package(),
            &prepared.file,
            Some(&prepared.prefix),
        )
    } else {
        crate::cmd::sig::unrecorded_breaking_advisory(root_pkg.package(), pkg_dir)
    };
    workspace.operational_warnings.signature =
        crate::cmd::sig::write_breaking_advisory(advisory, policy, &mut cap.stderr);

    // Phase 4b: resolve the enriched-IR cache from the build block's
    // `cache` field. `cache "<path>";` activates every on-disk
    // cache `kio` ships, sub-namespaced under that directory;
    // `cache ();` opts the package out entirely (every cache
    // lookup misses, every store is a no-op). The
    // enriched-IR cache then sits between structural recovery +
    // the optimization catalog and per-backend lowering, so a
    // package whose typed `Module<Prime>` hasn't changed skips
    // the recovery + optimization walk per module.
    //
    // Gated on [`cache::policy::caches_enabled`]: when the operator
    // hasn't opted in to the Kio-semantic caches, fall back to the
    // disabled variant regardless of what the build block declares.
    let enriched_cache = if crate::cache::policy::caches_enabled() {
        crate::cache::enriched::resolve_from_cache_field(pkg_dir, &build_block.cache)
    } else {
        crate::cache::enriched::EnrichedCache::disabled()
    };
    let emit_cache = if crate::cache::policy::caches_enabled() {
        crate::cache::emit::resolve_from_cache_field(pkg_dir, &build_block.cache)
    } else {
        crate::cache::emit::EmitCache::disabled()
    };
    let artifact_cache = if crate::cache::policy::caches_enabled() {
        crate::cache::artifact::resolve_from_cache_field(pkg_dir, &build_block.cache)
    } else {
        crate::cache::artifact::ArtifactCache::disabled()
    };
    let root_label = build_timing::package_label(root_pkg.package());

    // The backend-agnostic recover → optimize → route → annotate prefix is
    // shared across host backends and computed once. See
    // `SharedRoutedPackage`. Each
    // backend that recovers consumes this shared `Package<Routed>` instead
    // of recomputing the route + capability passes per target.
    let expected =
        (options.operation == Operation::Compare).then(super::output_check::Generated::default);
    let mut routed = SharedRoutedPackage::new(root_pkg, &enriched_cache, &root_label)
        .with_signature(prepared_build_signature.as_ref());
    if let Some(outputs) = &expected {
        routed.io = TargetIo::Compare(outputs);
    }

    // Compute the shared routed package on this thread, up front,
    // whenever more than one target is selected — before the rayon
    // per-target dispatch below fans out. The computation is itself
    // rayon-parallel (recover / route / capability passes), and
    // `SharedRoutedPackage`'s `OnceLock::get_or_init` parks whichever
    // backend loses the initialization race — i.e. it parks a rayon
    // worker. Triggering that init from *inside* the parallel dispatch
    // deadlocks the pool under load: the parked workers shrink the pool
    // while the initializer still needs it for its own parallel passes,
    // and rayon cannot steal work from a parked worker (observed as
    // every thread wedged in `futex_wait`, no child processes, no
    // progress). Forcing it here, with the whole pool free, means every
    // backend then reads an already-initialized value and never blocks.
    //
    // Several named targets may share one backend. Prime-only targets do
    // not consume the routed package; a lone target cannot race itself.
    if selected.len() > 1 && selected.iter().any(|target| target.backend != "kio-prime") {
        routed.get();
    }

    // Phase 5: dispatch. Targets emit in parallel via rayon — codegen
    // for one target is independent of any other, so the build
    // orchestrator fans the outer per-target loop across cores (per-item
    // parallelism within each target still applies). Results are
    // collected in input order so diagnostics and the chosen exit code
    // stay deterministic regardless of execution order.
    let dispatch_start = Instant::now();
    let dispatch = |target: &&TargetBlock| {
        output_guard.dispatch(pkg_dir, target.name(), || {
            dispatch_target(
                pkg_dir,
                target,
                &workspace,
                &routed,
                &emit_cache,
                &artifact_cache,
            )
        })
    };
    let results: Vec<_> = crate::maybe_par_iter!(selected).map(dispatch).collect();
    let dispatch_ms = build_timing::elapsed_ms(dispatch_start);
    build_timing::log_workspace(
        &root_label,
        selected.len(),
        typecheck_ms,
        dispatch_ms,
        build_timing::elapsed_ms(build_total_start),
    );
    for (target, result) in selected.iter().zip(results) {
        match result {
            Ok(portability_warnings) => {
                for warning in portability_warnings {
                    policy.write(&mut cap.stderr, ProblemCode::NonportableOutputPath, format_args!("target `{}` (out `{}`) and target `{}` in `{}` (out `{}`) have output paths that coincide or nest under Unicode case-insensitive comparison. Choose distinct directory names for a portable build.",
                        warning.target.escape_debug(),
                        warning.out.escape_debug(),
                        warning.other_target.escape_debug(),
                        DisplayPath(&warning.other_root),
                        warning.other_out.escape_debug()
                    ));
                    workspace
                        .operational_warnings
                        .output_portability
                        .push(warning);
                }
                for (warning, message) in target_naming_advisories(target) {
                    policy.write(
                        &mut cap.stderr,
                        warning.issue.code(),
                        format_args!("{message}"),
                    );
                    workspace.operational_warnings.native_naming.push(warning);
                }
            }
            Err(BackendError::UnknownBackend(msg)) => {
                if options.skip_unsupported && options.targets.is_empty() {
                    workspace
                        .operational_warnings
                        .skipped_targets
                        .push(target.name().to_owned());
                    policy.write(
                        &mut cap.stderr,
                        ProblemCode::SkippedUnsupportedTarget,
                        format_args!(
                            "skipping target '{}': no backend in this kio build",
                            target.name().escape_debug()
                        ),
                    );
                    continue;
                }
                cap_errln!(
                    cap,
                    "error: target `{}`: {msg}",
                    target.name().escape_debug()
                );
                return ExitCode::Build;
            }
            Err(BackendError::Build(msg)) => {
                cap_errln!(
                    cap,
                    "error: target `{}`: {msg}",
                    target.name().escape_debug()
                );
                return ExitCode::Build;
            }
        }
    }

    let status = workspace.operational_warnings.finish(
        &workspace.root_key.package_name,
        pkg_dir,
        &workspace.warnings,
        false,
        policy,
    );
    if status == ExitCode::Success
        && let Some(outputs) = expected
    {
        return outputs.compare(
            pkg_dir,
            cap,
            if prime_only {
                "kio-prime build"
            } else {
                "kio build"
            },
            options.index.as_ref(),
        );
    }
    status
}

// =========================================================================
// Package-marker discovery
// =========================================================================

enum PackageFileError {
    Missing,
    Multiple(Vec<PathBuf>),
    Io(std::io::Error),
}

/// Find the package's `<name>.pkg.kio` at the cwd root — the
/// package marker `kio build` checks before walking the source tree.
/// Subdirectories are not searched — the package file lives at the
/// package root per spec.
fn find_package_file(cwd: &Path) -> Result<PathBuf, PackageFileError> {
    let mut hits = Vec::new();
    for entry in fs::read_dir(cwd).map_err(PackageFileError::Io)? {
        let entry = entry.map_err(PackageFileError::Io)?;
        let path = entry.path();
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if crate::file_kind::is_package_file(name) {
            hits.push(path);
        }
    }
    match hits.len() {
        0 => Err(PackageFileError::Missing),
        1 => Ok(hits.into_iter().next().unwrap()),
        _ => {
            hits.sort();
            Err(PackageFileError::Multiple(hits))
        }
    }
}

fn check_unique_ids(bf: &BuildBlock) -> Result<(), String> {
    for (i, t) in bf.targets.iter().enumerate() {
        if bf.targets[..i].iter().any(|p| p.name() == t.name()) {
            return Err(format!(
                "duplicate target name `{}` in the build block (each name must be unique)",
                t.name().escape_debug()
            ));
        }
    }
    Ok(())
}

// =========================================================================
// Backend dispatch
// =========================================================================

/// Two failure modes from a backend. `Build` is a user-visible
/// configuration / source issue (unknown key, malformed `out`, …) and
/// maps to exit code 40. `UnknownBackend` is the specific case where
/// the target's backend header is unknown to this build of kio; the dispatch
/// loop in `run()` may treat it as a skip under
/// `--skip-unsupported-targets`, and otherwise surfaces it as a build
/// error.
#[cfg_attr(test, derive(Debug))]
enum BackendError {
    Build(String),
    UnknownBackend(String),
}

impl From<String> for BackendError {
    fn from(s: String) -> Self {
        BackendError::Build(s)
    }
}

/// The backend-agnostic recover → optimize → route → annotate prefix,
/// computed **once** per build and shared by all host backends.
///
/// Host backends consume an identical `Package<Routed>` derived from the
/// root `Package<Prime>`: `recover_and_optimize_package_cached` (enriched-
/// cache-backed) → `route::route_package` → `annotate_escapes` →
/// `annotate_lifetime`. Only the recover+optimize step is on-disk-cached;
/// the route + capability passes are not, so sharing the prefix also avoids
/// repeating those passes for each target.
///
/// Computing it here once realizes the enriched-cache module's contract
/// that recovery is paid "once per module per package-edit, not once per
/// (module, target) pair" — for the route + capability passes too.
///
/// Laziness via [`std::sync::OnceLock`] is load-bearing for the builds
/// that need *nothing*: an artifact-cache **hit** in the sole consuming
/// backend returns before it ever asks for the routed package, so a warm
/// single-target build computes nothing, and the kio-prime backend never
/// asks (it consumes `Package<Prime>` directly). When more than one
/// target is selected, the orchestrator forces the computation once up
/// front, before the rayon per-target dispatch, rather than letting a
/// backend trigger `get_or_init` mid-dispatch: the init is itself
/// rayon-parallel and `get_or_init` parks the losing backend's rayon
/// worker, which deadlocks the pool under load. See the dispatch phase
/// for the full argument. Either way the value is shared and the result
/// is byte-identical to each backend recomputing — only wall-clock moves.
struct SharedRoutedPackage<'a> {
    package: &'a crate::prime::typer::ValidatedPrimePackage,
    enriched_cache: &'a crate::cache::enriched::EnrichedCache,
    package_label: &'a str,
    routed: std::sync::OnceLock<Package<crate::ast::Routed>>,
    signature: Option<&'a PreparedBuildSignature>,
    io: TargetIo<'a>,
}

impl<'a> SharedRoutedPackage<'a> {
    fn new(
        package: &'a crate::prime::typer::ValidatedPrimePackage,
        enriched_cache: &'a crate::cache::enriched::EnrichedCache,
        package_label: &'a str,
    ) -> Self {
        Self {
            package,
            enriched_cache,
            package_label,
            routed: std::sync::OnceLock::new(),
            signature: None,
            io: TargetIo::Disk,
        }
    }

    fn with_signature(mut self, signature: Option<&'a PreparedBuildSignature>) -> Self {
        self.signature = signature;
        self
    }

    /// Borrow the shared `Package<Routed>`, computing it on first call.
    fn get(&self) -> &Package<crate::ast::Routed> {
        self.routed.get_or_init(|| {
            let prime_shape_start = Instant::now();
            build_timing::log_shared_package_shape(
                self.package_label,
                "prime",
                self.package.package(),
            );
            let prime_shape_ms = build_timing::elapsed_ms(prime_shape_start);

            let enriched_start = Instant::now();
            let recovered = crate::cache::enriched::recover_and_optimize_package_cached(
                self.package,
                self.enriched_cache,
            );
            let enriched_ms = build_timing::elapsed_ms(enriched_start);
            let enriched_shape_start = Instant::now();
            build_timing::log_shared_package_shape(self.package_label, "enriched", &recovered);
            let enriched_shape_ms = build_timing::elapsed_ms(enriched_shape_start);

            // Resolution lowering: `Package<Enriched>` → `Package<Routed>`,
            // carrying pre-classified call / value-position routing on each
            // node. Host backends consume the Routed phase directly.
            let route_start = Instant::now();
            let routed = crate::pass::route::route_package(&recovered);
            // Capability annotation: each pass stamps one position-specific
            // annotation on the Routed AST. `annotate_escapes` writes
            // `captured_from`, which `annotate_lifetime` reads to derive
            // `Lifetime`. JS ignores both annotations; the Rust backend reads
            // only the derived `Lifetime`.
            let routed = crate::pass::capabilities::annotate_escapes(routed);
            let routed = crate::pass::capabilities::annotate_lifetime(routed);
            let route_ms = build_timing::elapsed_ms(route_start);
            let routed_shape_start = Instant::now();
            build_timing::log_shared_package_shape(self.package_label, "routed", &routed);
            let routed_shape_ms = build_timing::elapsed_ms(routed_shape_start);

            build_timing::log_shared_prefix(
                self.package_label,
                &[
                    ("prime_shape", prime_shape_ms),
                    ("enriched", enriched_ms),
                    ("enriched_shape", enriched_shape_ms),
                    ("route", route_ms),
                    ("routed_shape", routed_shape_ms),
                ],
            );
            routed
        })
    }
}

pub(crate) fn target_naming_advisories(target: &TargetBlock) -> Vec<(NativeNamingWarning, String)> {
    let mut warnings = Vec::new();
    let Some(naming) = &target.naming else {
        return warnings;
    };
    let Ok(output) = native_package::Output::resolve(target) else {
        return warnings;
    };
    for entry in &naming.entries {
        let field = &entry.key;
        let name = entry.string_value();
        for (issue, reason, action) in [
            (
                NativeNamingIssue::Import,
                native_package::explicit_import_issue(&target.backend, field, name, output),
                "to import this library normally",
            ),
            (
                NativeNamingIssue::Windows,
                native_package::explicit_windows_issue(&target.backend, field, name, output),
                "for portable use",
            ),
        ] {
            if let Some(reason) = reason {
                let message = format!(
                    "target `{}`: {reason}. Choose a different `{field}` in the `naming` block {action} (configured: `{}`).",
                    target.name().escape_debug(),
                    name.escape_debug()
                );
                warnings.push((
                    NativeNamingWarning {
                        target: target.name().to_owned(),
                        field: field.clone(),
                        value: name.to_owned(),
                        issue,
                    },
                    message,
                ));
            }
        }
    }
    warnings
}

/// A target's signature input and output destination. The disk path keeps
/// the existing cache and preflight; a collected target touches neither.
#[derive(Clone, Copy)]
enum TargetIo<'a> {
    Disk,
    #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
    Collect(&'a MemoryOutput<'a>),
    Compare(&'a super::output_check::Generated),
}

#[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
#[derive(Default)]
struct MemoryOutput<'a> {
    signature: Option<&'a str>,
    files: std::sync::Mutex<std::collections::BTreeMap<PathBuf, Vec<u8>>>,
}

impl TargetIo<'_> {
    fn read_signature(self, cwd: &Path, package: &str) -> Result<Option<String>, BackendError> {
        #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
        if let Self::Collect(output) = self {
            return Ok(output.signature.map(str::to_owned));
        }
        read_sig_content(cwd, package)
    }

    fn destination(self, path: PathBuf) -> Result<PathBuf, BackendError> {
        #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
        if matches!(self, Self::Collect(_)) {
            return Ok(path);
        }
        crate::output_layout::output_entry(&path).map_err(BackendError::Build)
    }

    fn prepare(self, path: &Path, owner: &crate::output_layout::Owner) -> Result<(), BackendError> {
        match self {
            Self::Disk => owner.prepare(path).map_err(BackendError::Build)?,
            Self::Compare(generated) => {
                generated.write(
                    path,
                    &path.join(crate::package_collection::DISCOVERY_SKIP_MARKER),
                    owner.marker.as_bytes(),
                );
            }
            #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
            Self::Collect(_) => {}
        }
        Ok(())
    }

    fn create_dir(self, path: &Path) -> Result<(), BackendError> {
        if matches!(self, Self::Disk) {
            fs::create_dir_all(path).map_err(|error| {
                BackendError::Build(format!("cannot create `{}`: {error}", DisplayPath(path)))
            })?;
        }
        Ok(())
    }

    fn write(
        self,
        root: &Path,
        path: &Path,
        content: impl AsRef<[u8]>,
    ) -> Result<(), BackendError> {
        if let Self::Compare(generated) = self {
            generated.write(root, path, content.as_ref());
            return Ok(());
        }
        #[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
        if let Self::Collect(output) = self {
            let relative = path
                .strip_prefix(root)
                .expect("emitted file belongs to this target");
            assert!(
                relative
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
            );
            let mut files = output
                .files
                .lock()
                .expect("target output collector owns the write");
            if files
                .insert(relative.to_owned(), content.as_ref().to_vec())
                .is_some()
            {
                return Err(BackendError::Build(format!(
                    "target emits `{}` more than once",
                    DisplayPath(relative)
                )));
            }
            return Ok(());
        }
        fs::write(path, content).map_err(|error| {
            BackendError::Build(format!("cannot write `{}`: {error}", DisplayPath(path)))
        })
    }
}

/// Hand a target block off to the backend named by its header.
fn dispatch_target(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    emit_cache: &crate::cache::emit::EmitCache,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let root = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let backend = BuildTarget::from_id(&target.backend);
    if let Some(backend) = backend {
        backend
            .resolve_baseline(target)
            .map_err(BackendError::Build)?;
    }
    match backend {
        Some(BuildTarget::Js) => {
            js_backend(cwd, target, workspace, routed, emit_cache, artifact_cache)
        }
        Some(BuildTarget::Ts) => {
            ts_backend(cwd, target, workspace, routed, emit_cache, artifact_cache)
        }
        Some(BuildTarget::Go) => go_backend(cwd, target, workspace, routed, artifact_cache),
        Some(BuildTarget::Python) => python_backend(
            cwd,
            target,
            workspace,
            routed,
            artifact_cache,
            routed.signature,
        ),
        Some(BuildTarget::Java) => java_backend(cwd, target, workspace, routed, artifact_cache),
        Some(BuildTarget::Swift) => swift_backend(cwd, target, workspace, routed, artifact_cache),
        Some(BuildTarget::Haskell) => {
            haskell_backend(cwd, target, workspace, routed, artifact_cache)
        }
        Some(BuildTarget::KioPrime) => {
            kio_prime_backend(cwd, target, root, emit_cache, artifact_cache, routed.io)
        }
        Some(BuildTarget::Rust) => rust_backend(cwd, target, workspace, routed, artifact_cache),
        None => Err(BackendError::UnknownBackend(format!(
            "unknown backend `{}` (recognized: {})",
            target.backend,
            BuildTarget::ALL
                .iter()
                .map(|target| format!("`{}`", target.id()))
                .collect::<Vec<_>>()
                .join(", "),
        ))),
    }
}

#[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
pub(crate) fn target_for_collection<'a>(
    inputs: &'a crate::package_collection::PreparedBuildInputs,
    name: &str,
) -> Result<&'a TargetBlock, String> {
    let selected = output_guard::select(inputs, &[name.to_owned()])?;
    let Some(&index) = selected.first() else {
        return Err(format!(
            "unknown target name `{}` in the selected package",
            name.escape_debug()
        ));
    };
    let target = &inputs
        .manifest
        .package_file
        .build
        .as_ref()
        .expect("selected build block")
        .targets[index];
    NativeNames::resolve(target, &inputs.manifest.package_file.name)?;
    Ok(target)
}

#[cfg(all(feature = "surface", not(target_arch = "wasm32")))]
pub(crate) fn collect_target(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &mut check::TypedPackageCollection,
    signature: Option<&str>,
) -> Result<std::collections::BTreeMap<PathBuf, Vec<u8>>, String> {
    workspace
        .root_package
        .as_mut()
        .expect("a build always checks the root package")
        .prune_to_bridge_reachable();
    let root = workspace
        .root_package
        .as_ref()
        .expect("a build always checks the root package");
    let label = build_timing::package_label(root.package());
    let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
    let emit_cache = crate::cache::emit::EmitCache::disabled();
    let artifact_cache = crate::cache::artifact::ArtifactCache::disabled();
    let output = MemoryOutput {
        signature,
        ..MemoryOutput::default()
    };
    let io = TargetIo::Collect(&output);
    let prepared = prepare_signature_for_selected_targets(root.package(), cwd, &[target], io);
    let mut routed =
        SharedRoutedPackage::new(root, &enriched_cache, &label).with_signature(prepared.as_ref());
    routed.io = io;
    dispatch_target(
        cwd,
        target,
        workspace,
        &routed,
        &emit_cache,
        &artifact_cache,
    )
    .map_err(|error| match error {
        BackendError::Build(message) | BackendError::UnknownBackend(message) => message,
    })?;
    drop(routed);
    Ok(output
        .files
        .into_inner()
        .expect("target output collector owns all writes"))
}

fn native_names(
    target: &TargetBlock,
    package: &crate::prime::typer::ValidatedPrimePackage,
) -> Result<NativeNames, BackendError> {
    let source_name = &package
        .package_file()
        .expect("kio build validates the package before dispatch")
        .entry()
        .package_name;
    Ok(NativeNames::resolve(target, source_name)
        .map_err(BackendError::Build)?
        .expect("host targets have native names"))
}

/// The npm export map points at the generated ES module. Its `create` factory
/// keeps each package instance's module bindings in its own closure.
fn js_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    emit_cache: &crate::cache::emit::EmitCache,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Js.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output" | "runtime_checks") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Js.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    // The signature supplies historic name claims and participates in the
    // artifact key even when a retired host property has no live reader.
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "js",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "js",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();

    // The recover → optimize → route → annotate prefix is backend-agnostic
    // and computed once for the whole build (see `SharedRoutedPackage`),
    // so recovering backends share the same `Package<Routed>`.
    let recovered_routed = routed.get();

    let names = replay_js_ts_history_for_build(
        sig_content.as_deref(),
        &pkg_name,
        package.package(),
        routed.signature,
        BuildTarget::Js,
    )?;
    let sig = names.sealed.as_deref();
    let history = &names.exports;
    let host_history = &names.host;
    // A package build emits one factory module for the local package.
    let emit_start = Instant::now();
    let js = backends::js::lower_package_to_factory_module_with_histories(
        recovered_routed,
        Some(emit_cache),
        javascript_runtime_baseline(target),
        sig,
        history,
        host_history,
        native_package::check_host_boundary(target).map_err(BackendError::Build)?,
    )
    .map_err(|e| {
        BackendError::Build(format!(
            "cannot emit factory module for package `{pkg_name}`: {}",
            e.message
        ))
    })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);
    let out_file = target_dir.join(format!("{ns}.js"));
    let write_start = Instant::now();
    io.write(&target_dir, &out_file, js)?;
    if let Some(native_name) = native_name {
        let manifest = target_dir.join("package.json");
        io.write(
            &target_dir,
            &manifest,
            native_package::npm_manifest(&native_name, &ns, false),
        )?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "js",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// TypeScript backend. A **pure-skin** target: it writes `<ns>.js` by
/// reusing the JS lowering (`backends::js::lower_package_to_factory_module`)
/// with the same resolved namespace, so the runtime artifact is
/// **byte-identical** to `target=js`, plus a generated `<ns>.d.ts`
/// sidecar — the typed FFI skin (`backends::ts::lower_package_to_dts`).
/// The namespace (the shared artifact stem) defaults to the kio package
/// name. No separate body emitter: the
/// body *is* the JS backend's, and the `.d.ts` is type annotations for it
/// (per `specs/backends/ts.md`).
fn ts_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    emit_cache: &crate::cache::emit::EmitCache,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Ts.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output" | "runtime_checks") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Ts.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    // Both artifacts use the same historic names. The declaration file also
    // retains optional deprecated host properties and their type dependencies.
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "ts",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "ts",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();

    let recovered_routed = routed.get();

    let names = replay_js_ts_history_for_build(
        sig_content.as_deref(),
        &pkg_name,
        package.package(),
        routed.signature,
        BuildTarget::Ts,
    )?;
    let sig = names.sealed.as_deref();
    let history = &names.exports;
    let host_history = &names.host;

    // The `.js` is the JS backend's, byte-identical: the *same* emitter
    // entry point, same shared `Package<Routed>`, and same emit cache. The
    // `.d.ts` renders the live typed facade and any optional deprecated
    // declarations from sealed history.
    let emit_start = Instant::now();
    let js = backends::js::lower_package_to_factory_module_with_histories(
        recovered_routed,
        Some(emit_cache),
        javascript_runtime_baseline(target),
        sig,
        history,
        host_history,
        native_package::check_host_boundary(target).map_err(BackendError::Build)?,
    )
    .map_err(|e| {
        BackendError::Build(format!(
            "cannot emit factory module for package `{pkg_name}`: {}",
            e.message
        ))
    })?;
    let dts = backends::ts::lower_package_to_dts_with_histories(
        recovered_routed,
        &pkg_name,
        sig,
        history,
        host_history,
        &names.catalog,
    )
    .map_err(|e| {
        BackendError::Build(format!(
            "cannot emit `.d.ts` skin for package `{pkg_name}`: {}",
            e.message
        ))
    })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let write_start = Instant::now();
    let js_file = target_dir.join(format!("{ns}.js"));
    io.write(&target_dir, &js_file, js)?;
    let dts_file = target_dir.join(format!("{ns}.d.ts"));
    io.write(&target_dir, &dts_file, dts)?;
    if let Some(native_name) = native_name {
        let manifest = target_dir.join("package.json");
        io.write(
            &target_dir,
            &manifest,
            native_package::npm_manifest(&native_name, &ns, true),
        )?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "ts",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// Go backend. Validates target keys, creates the output directory, and
/// emits a self-contained multi-file Go package (`pkg.go`, `host.go`,
/// `shapes.go`, `ffi.go`, `kio_runtime.go`, all declaring the package's
/// namespace as their `package` clause) exposing `New(host)`.
/// The Go package clause and module path resolve independently. Every emitted file
/// lives flat at the top of the output directory (a Go package is one
/// directory). See `specs/backends/go.md` § Output layout.
fn go_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Go.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Go.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "go",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "go",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();

    let recovered_root = routed.get();

    let (sig, history) = match &sig_content {
        Some(content) => {
            let (sig, history) = replay_go_history_for_build(
                content,
                &pkg_name,
                package.package(),
                routed.signature,
            )?;
            (Some(sig), history)
        }
        None => (None, std::borrow::Cow::Borrowed(&[][..])),
    };
    let emit_start = Instant::now();
    let go_pkg =
        backends::go::lower_package_with_history(recovered_root, &ns, sig.as_deref(), &history)
            .map_err(|e| {
                BackendError::Build(format!("cannot emit package for `{pkg_name}`: {e}"))
            })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let write_start = Instant::now();
    let write = |rel: &str, content: &str| -> Result<(), BackendError> {
        let path = target_dir.join(rel);
        io.write(&target_dir, &path, content)
    };
    write("pkg.go", &go_pkg.pkg_go)?;
    write("host.go", &go_pkg.host_go)?;
    write("shapes.go", &go_pkg.shapes_go)?;
    write("ffi.go", &go_pkg.ffi_go)?;
    write(backends::go::RUNTIME_SUPPORT_FILE_PATH, &go_pkg.runtime_go)?;
    let baseline = BuildTarget::Go
        .resolve_baseline(target)
        .map_err(BackendError::Build)?
        .expect("Go has a generation baseline");
    if let Some(native_name) = native_name {
        write(
            "go.mod",
            &native_package::go_manifest(&native_name, baseline),
        )?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "go",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

type PythonNameDeltas = (
    Vec<crate::backends::public_names::PublicNameDelta>,
    Vec<crate::backends::public_names::PublicNameDelta>,
);

struct PreparedBuildSignature {
    source: String,
    file: crate::ast::SignatureFile<crate::ast::Surface>,
    prefix: crate::sig::ValidatedSignaturePrefix,
    sealed: (u32, crate::sig::ReplayedInterface),
    js_ts_history: Option<Vec<crate::backends::public_names::PublicNameDelta>>,
    ts_catalog_history: Option<Result<Vec<crate::backends::public_names::PublicNameDelta>, String>>,
    js_ts_host_history: Option<Result<Vec<crate::backends::public_names::PublicNameDelta>, String>>,
    go_history: Option<Result<Vec<crate::backends::public_names::PublicNameDelta>, String>>,
    rust_name_history: Option<crate::backends::rust::RustNameHistories>,
    python_history: Option<Result<PythonNameDeltas, String>>,
    java_history: Option<Result<Vec<crate::backends::public_names::PublicNameDelta>, String>>,
    swift_history: std::collections::BTreeMap<
        String,
        Result<Vec<crate::backends::public_names::PublicNameDelta>, String>,
    >,
    haskell_history: std::collections::BTreeMap<
        String,
        Result<crate::backends::haskell::HaskellPublicHistory, String>,
    >,
}

fn prepare_signature_for_selected_targets(
    package: &Package<crate::ast::Prime>,
    pkg_dir: &Path,
    selected: &[&TargetBlock],
    io: TargetIo<'_>,
) -> Option<PreparedBuildSignature> {
    if selected.iter().any(|target| {
        matches!(
            BuildTarget::from_id(&target.backend),
            Some(
                BuildTarget::Js
                    | BuildTarget::Ts
                    | BuildTarget::Go
                    | BuildTarget::Python
                    | BuildTarget::Java
                    | BuildTarget::Swift
                    | BuildTarget::Haskell
                    | BuildTarget::Rust
            )
        )
    }) {
        let package_name = &package
            .package_file()
            .expect("validated package")
            .package_name;
        let namespaces_for = |backend: BuildTarget| {
            selected
                .iter()
                .filter(|target| BuildTarget::from_id(&target.backend) == Some(backend))
                .map(|target| {
                    NativeNames::resolve(target, package_name)
                        .expect("preflight validates native names")
                        .expect("host targets have native names")
                        .code
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        let haskell_namespaces = namespaces_for(BuildTarget::Haskell);
        let swift_namespaces = namespaces_for(BuildTarget::Swift);
        let backends = selected
            .iter()
            .filter_map(|target| BuildTarget::from_id(&target.backend))
            .collect::<Vec<_>>();
        prepare_build_signature_from_source(
            package,
            io.read_signature(pkg_dir, package_name).ok()??,
            &haskell_namespaces,
            &swift_namespaces,
            &backends,
        )
    } else {
        None
    }
}

fn prepare_build_signature_from_source(
    package: &Package<crate::ast::Prime>,
    source: String,
    namespaces: &std::collections::BTreeSet<String>,
    swift_namespaces: &std::collections::BTreeSet<String>,
    backends: &[BuildTarget],
) -> Option<PreparedBuildSignature> {
    let package_name = &package.package_file()?.package_name;
    let file = crate::pass::parser::parse_signature_file(&source, Some(package_name)).ok()?;
    let mut indexes = namespaces
        .iter()
        .map(|namespace| {
            (
                namespace.clone(),
                crate::backends::haskell::HaskellHistoryIndex::new(package, &file, namespace),
            )
        })
        .collect::<Vec<_>>();
    let mut swift_indexes = swift_namespaces
        .iter()
        .map(|namespace| {
            (
                namespace.clone(),
                crate::backends::swift::SwiftHistoryIndex::new(package, &file, namespace),
            )
        })
        .collect::<Vec<_>>();
    let mut java_index = backends
        .contains(&BuildTarget::Java)
        .then(|| crate::backends::java::JavaHistoryIndex::new(package, &file));
    let ts = backends.contains(&BuildTarget::Ts);
    let js_ts = ts || backends.contains(&BuildTarget::Js);
    let go = backends.contains(&BuildTarget::Go);
    let rust = backends.contains(&BuildTarget::Rust);
    let python = backends.contains(&BuildTarget::Python);
    let mut type_catalog =
        ts.then(|| crate::backends::ts::TypeCatalogNameHistory::new(package, &file));
    let mut js_ts_index =
        js_ts.then(|| crate::backends::js::ReturnNameHistory::new(package, &file));
    let mut js_ts_host_index =
        js_ts.then(|| crate::backends::js::HostNameHistory::new(package, &file));
    let mut go_index = go.then(|| crate::backends::go::GoHistoryIndex::new(package, &file));
    let mut rust_name_index =
        rust.then(|| crate::backends::rust::RustNameHistory::new(package, &file));
    let mut python_index =
        python.then(|| crate::backends::python::PythonNameHistory::new(package, &file));
    let prefix = crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
        for (_, index) in &mut indexes {
            index.observe(generation, epoch);
        }
        for (_, index) in &mut swift_indexes {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut java_index {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut js_ts_index {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut type_catalog {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut js_ts_host_index {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut go_index {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut rust_name_index {
            index.observe(generation, epoch);
        }
        if let Some(index) = &mut python_index {
            index.observe(generation, epoch);
        }
    })
    .ok()?;
    let sealed = (file.version.saturating_sub(1), prefix.sealed());
    let haskell_history = indexes
        .into_iter()
        .map(|(namespace, index)| (namespace, index.finish()))
        .collect();
    Some(PreparedBuildSignature {
        source,
        file,
        prefix,
        sealed,
        swift_history: swift_indexes
            .into_iter()
            .map(|(namespace, index)| (namespace, index.finish()))
            .collect(),
        java_history: java_index.map(|index| index.finish()),
        js_ts_history: js_ts_index.map(|index| index.finish()),
        ts_catalog_history: type_catalog.map(|index| index.finish_checked()),
        js_ts_host_history: js_ts_host_index.map(|index| index.finish_checked()),
        go_history: go_index.map(|index| index.finish()),
        rust_name_history: rust_name_index
            .map(|index| index.finish())
            .transpose()
            .ok()?,
        python_history: python_index.map(|index| index.finish()),
        haskell_history,
    })
}

/// The wheel's distribution name and the import package that owns `create`
/// resolve independently.
fn python_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
    prepared: Option<&PreparedBuildSignature>,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Python.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output" | "runtime_checks") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Python.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();
    let sig_content = io.read_signature(cwd, &pkg_name)?;
    // Export spellings can depend on sealed history. Validate the complete
    // changelog before cache lookup and include its bytes in the key.
    let (export_history, host_history) = match &sig_content {
        Some(content) => {
            replay_python_export_history(content, &pkg_name, package.package(), prepared)?
        }
        None => (
            std::borrow::Cow::Borrowed([].as_slice()),
            std::borrow::Cow::Borrowed([].as_slice()),
        ),
    };
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "python",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "python",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let recovered_routed = routed.get();

    let emit_start = Instant::now();
    let (py, stub) = backends::python::emit::lower_package_with_histories(
        recovered_routed,
        &ns,
        &export_history,
        &host_history,
        native_package::check_host_boundary(target).map_err(BackendError::Build)?,
    )
    .map_err(|e| {
        BackendError::Build(format!(
            "cannot emit Python artifacts for package `{pkg_name}`: {}",
            e.message
        ))
    })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let write_start = Instant::now();
    let source_dir = target_dir.join("src");
    let stub_dir = source_dir.join(&ns);
    io.create_dir(&stub_dir)?;
    let py_file = stub_dir.join("__init__.py");
    io.write(&target_dir, &py_file, py)?;
    for (relative, content) in stub.files() {
        let stub_file = stub_dir.join(relative);
        io.write(&target_dir, &stub_file, content)?;
    }
    for (relative, content) in stub.companion_files() {
        let file = source_dir.join(relative);
        let parent = file
            .parent()
            .expect("a static companion has its support directory");
        io.create_dir(parent)?;
        io.write(&target_dir, &file, content)?;
    }
    io.create_dir(&source_dir.join("kio_static"))?;
    let baseline = BuildTarget::Python
        .resolve_baseline(target)
        .map_err(BackendError::Build)?
        .expect("Python has a generation baseline");
    if let Some(native_name) = native_name {
        let (manifest, setup, source_manifest, pth) =
            native_package::python_metadata(&native_name, &ns, baseline);
        for (relative, contents) in [
            ("pyproject.toml", manifest.as_str()),
            ("setup.py", setup.as_str()),
            ("MANIFEST.in", source_manifest.as_str()),
            ("kio-support.pth", pth.as_str()),
        ] {
            let path = target_dir.join(relative);
            io.write(&target_dir, &path, contents)?;
        }
    }
    io.write(&target_dir, &source_dir.join("kio_static/py.typed"), "")?;
    io.write(&target_dir, &stub_dir.join("py.typed"), "")?;
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "python",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// Java backend. Validates target keys, creates the output directory,
/// and emits the four-file typed facade (`<Handle>.java`,
/// `<Handle>Host.java`, `Shapes.java`, `KioRuntime.java`) under the
/// package-namespace directory per `specs/backends/java.md`.
fn java_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Java.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Java.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: namespace_str,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "java",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "java",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }

    let recovered_routed = routed.get();

    let (sig, history) = match &sig_content {
        Some(content) => {
            let (sig, history) = replay_java_history_for_build(
                content,
                &pkg_name,
                package.package(),
                routed.signature,
            )?;
            (Some(sig), history)
        }
        None => (None, std::borrow::Cow::Borrowed(&[][..])),
    };
    let emit_start = Instant::now();
    let java = backends::java::lower_package_with_history(
        recovered_routed,
        &namespace_str,
        sig.as_deref(),
        &history,
    )
    .map_err(|e| {
        BackendError::Build(format!(
            "cannot emit Java source for package `{pkg_name}`: {}",
            e.message
        ))
    })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let write_start = Instant::now();
    let ns_dir = namespace_str
        .split('.')
        .fold(target_dir.clone(), |dir, seg| dir.join(seg));
    io.create_dir(&ns_dir)?;
    let write = |name: &str, content: &str| -> Result<(), BackendError> {
        let path = ns_dir.join(name);
        io.write(&target_dir, &path, content)
    };
    write(&format!("{}.java", java.handle), &java.handle_java)?;
    write(&format!("{}Host.java", java.handle), &java.host_java)?;
    write("Shapes.java", &java.shapes_java)?;
    write("KioRuntime.java", &java.runtime_java)?;
    let baseline = BuildTarget::Java
        .resolve_baseline(target)
        .map_err(BackendError::Build)?
        .expect("Java has a generation baseline");
    if let Some(native_name) = native_name {
        let manifest = target_dir.join("pom.xml");
        io.write(
            &target_dir,
            &manifest,
            native_package::java_manifest(&pkg_name, &native_name, &namespace_str, baseline),
        )?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "java",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// SwiftPM selects the library by product name. Host code imports the module
/// that exposes `create(host:)`.
fn swift_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Swift.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Swift.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "swift",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "swift",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();

    let recovered_root = routed.get();

    let (sig, history) = match &sig_content {
        Some(content) => {
            let (sig, history) = replay_swift_history_for_build(
                content,
                &pkg_name,
                &ns,
                package.package(),
                routed.signature,
            )?;
            (Some(sig), history)
        }
        None => (None, std::borrow::Cow::Borrowed(&[][..])),
    };
    let emit_start = Instant::now();
    let swift_pkg =
        backends::swift::lower_package_with_history(recovered_root, &ns, sig.as_deref(), &history)
            .map_err(|e| {
                BackendError::Build(format!("cannot emit package for `{pkg_name}`: {e}"))
            })?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let write_start = Instant::now();
    let write = |rel: &str, content: &str| -> Result<(), BackendError> {
        let path = target_dir.join(rel);
        io.write(&target_dir, &path, content)
    };
    write("pkg.swift", &swift_pkg.pkg_swift)?;
    write("host.swift", &swift_pkg.host_swift)?;
    write("shapes.swift", &swift_pkg.shapes_swift)?;
    write("ffi.swift", &swift_pkg.ffi_swift)?;
    write(
        backends::swift::RUNTIME_SUPPORT_FILE_PATH,
        &swift_pkg.runtime_swift,
    )?;
    let baseline = BuildTarget::Swift
        .resolve_baseline(target)
        .map_err(BackendError::Build)?
        .expect("Swift has a generation baseline");
    if let Some(native_name) = native_name {
        write(
            "Package.swift",
            &native_package::swift_manifest(&native_name, &ns, baseline),
        )?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "swift",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// The Cabal library exposes the root module containing `create` and the
/// source-owned public modules. Dotted module names map to directories.
fn haskell_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::Haskell.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Haskell.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: ns,
        dependency: native_name,
    } = native_names(target, package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let sig_content = io.read_signature(
        cwd,
        &package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "haskell",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "haskell",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }

    let pkg_name = package
        .package_file()
        .expect("kio build validates the root package file before backend dispatch")
        .entry()
        .package_name
        .clone();

    let recovered_root = routed.get();

    let (sig, history) = match &sig_content {
        Some(content) => {
            let (sig, history) = replay_haskell_history_for_build(
                content,
                &pkg_name,
                &ns,
                package.package(),
                routed.signature,
            )?;
            (Some(sig), history)
        }
        None => (None, std::borrow::Cow::Owned(Default::default())),
    };
    let emit_start = Instant::now();
    let (haskell_pkg, exposed) = backends::haskell::lower_package_with_history(
        recovered_root,
        &ns,
        native_name.as_deref(),
        sig.as_deref(),
        &history,
    )
    .map_err(|e| BackendError::Build(format!("cannot emit package for `{pkg_name}`: {e}")))?;
    let emit_ms = build_timing::elapsed_ms(emit_start);

    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let write_start = Instant::now();
    // Use the same module classification as Cabal, including names allocated
    // to avoid collisions between user modules and support modules.
    let write_module = |name: &str, content: &str| -> Result<(), BackendError> {
        let mut path = target_dir.clone();
        if native_name.is_none() {
            path.push(
                if exposed
                    .binary_search_by(|item| item.as_str().cmp(name))
                    .is_ok()
                {
                    "public"
                } else {
                    "private"
                },
            );
        }
        path.extend(name.split('.'));
        path.set_extension("hs");
        io.create_dir(path.parent().expect("a module belongs to its output root"))?;
        io.write(&target_dir, &path, content)
    };
    write_module(&ns, &haskell_pkg.root_module)?;
    for group in [
        &haskell_pkg.owner_type_modules,
        &haskell_pkg.owner_host_modules,
        &haskell_pkg.public_modules,
        &haskell_pkg.internal_modules,
        &haskell_pkg.member_modules,
        &haskell_pkg.interface_modules,
    ] {
        for (module, content) in group {
            write_module(module, content)?;
        }
    }
    write_module(&haskell_pkg.core_module.0, &haskell_pkg.core_module.1)?;
    if native_name.is_some() {
        let (file, contents) = &haskell_pkg.cabal_manifest;
        io.write(&target_dir, &target_dir.join(file), contents)?;
    }
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "haskell",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("emit", emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

/// Preserve the relative path required by `mod a/b;` so the emitted
/// `a/b.kio` passes the [module-name rules](../../../specs/package.md#module-name-rules)
/// when the output directory is checked as a fresh package.
fn module_file_relpath(declared_path: &crate::ast::ModulePath) -> PathBuf {
    let segs: Vec<&str> = declared_path
        .segments
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    let mut path = PathBuf::new();
    for seg in &segs[..segs.len().saturating_sub(1)] {
        path.push(seg);
    }
    path.push(format!("{}.kio", segs.last().copied().unwrap_or("module")));
    path
}

fn artifact_key_for_workspace(
    target_id: &str,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    sig_content: Option<&str>,
) -> crate::cache::artifact::ArtifactCacheKey {
    #[cfg(test)]
    cache_work_counters::record_artifact_key();
    let target_profile = artifact_target_profile(target);
    let mut input = String::new();
    input.push_str("root\n");
    if let Some(root) = &workspace.root_package {
        append_package_fingerprint(&mut input, root, sig_content);
    }
    crate::cache::artifact::ArtifactCacheKey::new(
        CacheTarget::new(target_id),
        ArtifactTargetProfileFingerprint::from_bytes(target_profile.as_bytes()),
        ArtifactInputFingerprint::from_parts(&[input.as_bytes()]),
    )
}

fn artifact_key_for_package(
    target_id: &str,
    target: &TargetBlock,
    package: &crate::prime::typer::ValidatedPrimePackage,
    sig_content: Option<&str>,
) -> crate::cache::artifact::ArtifactCacheKey {
    #[cfg(test)]
    cache_work_counters::record_artifact_key();
    let target_profile = artifact_target_profile(target);
    let mut input = String::new();
    append_package_fingerprint(&mut input, package, sig_content);
    crate::cache::artifact::ArtifactCacheKey::new(
        CacheTarget::new(target_id),
        ArtifactTargetProfileFingerprint::from_bytes(target_profile.as_bytes()),
        ArtifactInputFingerprint::from_parts(&[input.as_bytes()]),
    )
}

fn javascript_runtime_baseline(target: &TargetBlock) -> &'static str {
    let backend =
        BuildTarget::from_id(&target.backend).expect("backend dispatch validates the backend");
    let baseline = backend
        .resolve_baseline(target)
        .expect("backend dispatch validates the baseline")
        .expect("host backends have a generation baseline");
    backend.javascript_runtime_baseline(baseline)
}

fn artifact_target_profile(target: &TargetBlock) -> String {
    let baseline = BuildTarget::from_id(&target.backend)
        .expect("backend dispatch validates the backend")
        .resolve_baseline(target)
        .expect("backend dispatch validates the baseline before cache lookup");
    format!("{target:?};resolved-baseline={baseline:?}")
}

fn artifact_key_for_workspace_if_enabled(
    cache: &crate::cache::artifact::ArtifactCache,
    target_id: &str,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    sig_content: Option<&str>,
) -> Option<crate::cache::artifact::ArtifactCacheKey> {
    cache
        .is_enabled()
        .then(|| artifact_key_for_workspace(target_id, target, workspace, sig_content))
}

fn artifact_key_for_package_if_enabled(
    cache: &crate::cache::artifact::ArtifactCache,
    target_id: &str,
    target: &TargetBlock,
    package: &crate::prime::typer::ValidatedPrimePackage,
    sig_content: Option<&str>,
) -> Option<crate::cache::artifact::ArtifactCacheKey> {
    cache
        .is_enabled()
        .then(|| artifact_key_for_package(target_id, target, package, sig_content))
}

fn restore_cached_artifact(
    cache: &crate::cache::artifact::ArtifactCache,
    key: Option<&crate::cache::artifact::ArtifactCacheKey>,
    target_dir: &Path,
    owner: &crate::output_layout::Owner,
) -> bool {
    key.is_some_and(|key| cache.restore_owned(key, target_dir, owner))
}

fn store_cached_artifact(
    cache: &crate::cache::artifact::ArtifactCache,
    key: Option<&crate::cache::artifact::ArtifactCacheKey>,
    target_dir: &Path,
) {
    if let Some(key) = key {
        cache.store(key, target_dir);
    }
}

/// Fold a package's identity into the artifact-cache fingerprint: every
/// module's Kio′ bytes, the package file's bytes, and — when the caller's
/// output depends on a `*.sig.kio` changelog — the verbatim signature-file
/// content.
///
/// The sig is a **declared, committed build input** (compatibility
/// facades re-emit retained host items from it, so build output is
/// `f(source, sig)`); folding its content here is the required cache
/// invariant from `specs/versioning.md` § The signature artifact, so a
/// sealed sig change on otherwise-fixed `.kio` source regenerates a
/// different package artifact rather than serving a stale one. Folding the
/// verbatim bytes (rather than the replayed interface) also busts the key on a
/// draft-only edit — a spurious-but-sound miss, since build output
/// tracks only the last sealed generation. A backend whose artifacts are
/// independent of signature history may pass `None` after separately
/// validating a present changelog.
fn append_package_fingerprint(
    out: &mut String,
    package: &crate::prime::typer::ValidatedPrimePackage,
    sig_content: Option<&str>,
) {
    for (module_key, entry) in package.modules() {
        out.push_str("mod ");
        out.push_str(module_key);
        out.push('\n');
        #[cfg(test)]
        cache_work_counters::record_artifact_render();
        out.push_str(&kio_prime::emit_module(entry));
        out.push('\n');
    }
    if let Some(entry) = package.package_file() {
        out.push_str("pkg ");
        out.push_str(&entry.entry().package_name);
        out.push('\n');
        #[cfg(test)]
        cache_work_counters::record_artifact_render();
        out.push_str(&kio_prime::emit_package_file(entry));
        out.push('\n');
    }
    if let Some(sig) = sig_content {
        out.push_str("sig\n");
        out.push_str(sig);
        out.push('\n');
    }
}

/// Read the package's on-disk `<pkg_name>.sig.kio` content, or `None`
/// when the package ships no signature changelog. Compatibility facades feed
/// the verbatim bytes to [`append_package_fingerprint`] and parse + replay
/// them after an artifact miss. A live-only backend may instead validate them
/// before a cache lookup without including them in the key. A read error other
/// than "not found" is surfaced as a build error — a present-but-unreadable
/// sig is an input the build can't honor, not a silent skip.
fn read_sig_content(cwd: &Path, package_name: &str) -> Result<Option<String>, BackendError> {
    let path = cwd.join(format!("{package_name}.sig.kio"));
    match fs::read_to_string(&path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(BackendError::Build(format!(
            "cannot read signature changelog `{}`: {e}",
            DisplayPath(&path)
        ))),
    }
}

/// Parse + replay a `*.sig.kio` content into `(version, replayed)` for
/// compatibility-facade emission. The header's `v(N)` names the open draft;
/// compatibility output observes only the last sealed generation `v(N-1)`.
/// The whole changelog is replay-validated first so an incoherent draft stays
/// a build error, but the returned interface is replayed only through that
/// sealed boundary. The package-name coherence is checked by the parser
/// (`Some(package_name)` — the file is `<package_name>.sig.kio` and its
/// header must agree).
fn replay_sig_for_build(
    sig_content: &str,
    package_name: &str,
) -> Result<(u32, crate::sig::ReplayedInterface), BackendError> {
    let file = crate::pass::parser::parse_signature_file(sig_content, Some(package_name)).map_err(
        |e| {
            BackendError::Build(format!(
                "signature changelog `{package_name}.sig.kio` failed to parse: {}",
                e.diag().1
            ))
        },
    )?;
    crate::sig::replay(&file).map_err(|e| {
        BackendError::Build(format!(
            "signature changelog `{package_name}.sig.kio` failed to replay: {}",
            e.diag().1
        ))
    })?;
    let version = file.version.saturating_sub(1);
    let replayed = crate::sig::replay_through(&file, version).map_err(|e| {
        BackendError::Build(format!(
            "signature changelog `{package_name}.sig.kio` failed to replay through its last sealed generation: {}",
            e.diag().1
        ))
    })?;
    Ok((version, replayed))
}

fn replay_sig_for_build_with_prepared<'a>(
    sig_content: &str,
    package_name: &str,
    prepared: Option<&'a PreparedBuildSignature>,
) -> Result<std::borrow::Cow<'a, (u32, crate::sig::ReplayedInterface)>, BackendError> {
    if let Some(prepared) = prepared
        .filter(|prepared| prepared.source == sig_content && prepared.file.pkg == package_name)
    {
        prepared.prefix.validate(&prepared.file).map_err(|e| {
            BackendError::Build(format!(
                "signature changelog `{package_name}.sig.kio` failed to replay: {}",
                e.diag().1
            ))
        })?;
        return Ok(std::borrow::Cow::Borrowed(&prepared.sealed));
    }
    replay_sig_for_build(sig_content, package_name).map(std::borrow::Cow::Owned)
}

#[derive(Default)]
struct JsTsHistory<'a> {
    sealed: Option<std::borrow::Cow<'a, (u32, crate::sig::ReplayedInterface)>>,
    exports: std::borrow::Cow<'a, [crate::backends::public_names::PublicNameDelta]>,
    host: std::borrow::Cow<'a, [crate::backends::public_names::PublicNameDelta]>,
    catalog: std::borrow::Cow<'a, [crate::backends::public_names::PublicNameDelta]>,
}

fn replay_js_ts_history_for_build<'a>(
    source: Option<&str>,
    package_name: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
    target: BuildTarget,
) -> Result<JsTsHistory<'a>, BackendError> {
    let Some(source) = source else {
        return Ok(JsTsHistory::default());
    };
    let typescript = target == BuildTarget::Ts;
    let catalog_error = |error: &String| {
        BackendError::Build(format!(
            "cannot plan TypeScript catalog names for `{package_name}`: {error}"
        ))
    };
    if let Some(prepared) = prepared.filter(|prepared| {
        prepared.source == source
            && prepared.file.pkg == package_name
            && prepared.js_ts_history.is_some()
            && prepared.js_ts_host_history.is_some()
            && (!typescript || prepared.ts_catalog_history.is_some())
    }) {
        prepared.prefix.validate(&prepared.file).map_err(|e| {
            BackendError::Build(format!(
                "signature changelog `{package_name}.sig.kio` failed to replay: {}",
                e.diag().1
            ))
        })?;
        let host_history = prepared
            .js_ts_host_history
            .as_ref()
            .expect("history checked above")
            .as_ref()
            .map_err(|error| {
                BackendError::Build(format!(
                    "cannot plan JS/TS host names for `{package_name}`: {error}"
                ))
            })?;
        let catalog = if typescript {
            prepared
                .ts_catalog_history
                .as_ref()
                .expect("TypeScript history checked above")
                .as_ref()
                .map_err(catalog_error)?
                .as_slice()
        } else {
            &[]
        };
        return Ok(JsTsHistory {
            sealed: Some(std::borrow::Cow::Borrowed(&prepared.sealed)),
            exports: std::borrow::Cow::Borrowed(
                prepared
                    .js_ts_history
                    .as_deref()
                    .expect("history checked above"),
            ),
            host: std::borrow::Cow::Borrowed(host_history),
            catalog: std::borrow::Cow::Borrowed(catalog),
        });
    }
    let file =
        crate::pass::parser::parse_signature_file(source, Some(package_name)).map_err(|e| {
            BackendError::Build(format!(
                "signature changelog `{package_name}.sig.kio` failed to parse: {}",
                e.diag().1
            ))
        })?;
    let mut catalog =
        typescript.then(|| crate::backends::ts::TypeCatalogNameHistory::new(package, &file));
    let mut index = crate::backends::js::ReturnNameHistory::new(package, &file);
    let mut host_index = crate::backends::js::HostNameHistory::new(package, &file);
    let prefix = crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
        if let Some(catalog) = &mut catalog {
            catalog.observe(generation, epoch);
        }
        index.observe(generation, epoch);
        host_index.observe(generation, epoch);
    })
    .map_err(|e| {
        BackendError::Build(format!(
            "signature changelog `{package_name}.sig.kio` failed to replay: {}",
            e.diag().1
        ))
    })?;
    prefix.validate(&file).map_err(|e| {
        BackendError::Build(format!(
            "signature changelog `{package_name}.sig.kio` failed to replay: {}",
            e.diag().1
        ))
    })?;
    Ok(JsTsHistory {
        sealed: Some(std::borrow::Cow::Owned((
            file.version.saturating_sub(1),
            prefix.sealed(),
        ))),
        exports: std::borrow::Cow::Owned(index.finish()),
        host: std::borrow::Cow::Owned(host_index.finish_checked().map_err(|error| {
            BackendError::Build(format!(
                "cannot plan JS/TS host names for `{package_name}`: {error}"
            ))
        })?),
        catalog: std::borrow::Cow::Owned(
            catalog
                .map(|c| c.finish_checked())
                .transpose()
                .map_err(|e| catalog_error(&e))?
                .unwrap_or_default(),
        ),
    })
}

type SealedBuildInterface = (u32, crate::sig::ReplayedInterface);
type BuildNameDeltas = [crate::backends::public_names::PublicNameDelta];
type BuildHistoryReplay<'a, H> = Result<
    (
        std::borrow::Cow<'a, SealedBuildInterface>,
        std::borrow::Cow<'a, H>,
    ),
    BackendError,
>;
type PythonBuildHistory<'a> = (
    std::borrow::Cow<'a, BuildNameDeltas>,
    std::borrow::Cow<'a, BuildNameDeltas>,
);

fn parse_build_history_signature(
    source: &str,
    package_name: &str,
) -> Result<crate::ast::SignatureFile<crate::ast::Surface>, BackendError> {
    crate::pass::parser::parse_signature_file(source, Some(package_name)).map_err(|error| {
        BackendError::Build(format!(
            "signature changelog `{package_name}.sig.kio` failed to parse: {}",
            error.diag().1
        ))
    })
}

fn check_build_signature_prefix(
    file: &crate::ast::SignatureFile<crate::ast::Surface>,
    prefix: &crate::sig::ValidatedSignaturePrefix,
) -> Result<(), BackendError> {
    prefix.validate(file).map_err(|error| {
        BackendError::Build(format!(
            "signature changelog `{}.sig.kio` failed to replay: {}",
            file.pkg,
            error.diag().1
        ))
    })
}

fn replay_build_signature_history(
    file: &crate::ast::SignatureFile<crate::ast::Surface>,
    mut observe: impl FnMut(u32, crate::sig::SignatureEpoch<'_>),
) -> Result<crate::sig::ValidatedSignaturePrefix, BackendError> {
    let prefix =
        crate::sig::validate_signature_prefix_observed(file, &mut observe).map_err(|error| {
            BackendError::Build(format!(
                "signature changelog `{}.sig.kio` failed to replay: {}",
                file.pkg,
                error.diag().1
            ))
        })?;
    check_build_signature_prefix(file, &prefix)?;
    Ok(prefix)
}

fn replay_haskell_history_for_build<'a>(
    source: &str,
    package_name: &str,
    namespace: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
) -> BuildHistoryReplay<'a, crate::backends::haskell::HaskellPublicHistory> {
    if let Some(prepared) = prepared.filter(|prepared| {
        prepared.source == source
            && prepared.file.pkg == package_name
            && prepared.haskell_history.contains_key(namespace)
    }) {
        check_build_signature_prefix(&prepared.file, &prepared.prefix)?;
        let history = prepared.haskell_history[namespace]
            .as_ref()
            .map_err(|error| {
                BackendError::Build(format!(
                    "cannot plan Haskell names for `{package_name}`: {error}"
                ))
            })?;
        return Ok((
            std::borrow::Cow::Borrowed(&prepared.sealed),
            std::borrow::Cow::Borrowed(history),
        ));
    }
    let file = parse_build_history_signature(source, package_name)?;
    let mut index = crate::backends::haskell::HaskellHistoryIndex::new(package, &file, namespace);
    let prefix = replay_build_signature_history(&file, |generation, epoch| {
        index.observe(generation, epoch);
    })?;
    let history = index.finish().map_err(|error| {
        BackendError::Build(format!(
            "cannot plan Haskell names for `{package_name}`: {error}"
        ))
    })?;
    Ok((
        std::borrow::Cow::Owned((file.version.saturating_sub(1), prefix.sealed())),
        std::borrow::Cow::Owned(history),
    ))
}

fn replay_go_history_for_build<'a>(
    source: &str,
    package_name: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
) -> BuildHistoryReplay<'a, BuildNameDeltas> {
    if let Some(prepared) = prepared.filter(|prepared| {
        prepared.source == source
            && prepared.file.pkg == package_name
            && prepared.go_history.is_some()
    }) {
        check_build_signature_prefix(&prepared.file, &prepared.prefix)?;
        let history = prepared
            .go_history
            .as_ref()
            .expect("history checked above")
            .as_ref()
            .map_err(|error| {
                BackendError::Build(format!(
                    "cannot plan Go names for `{package_name}`: {error}"
                ))
            })?;
        return Ok((
            std::borrow::Cow::Borrowed(&prepared.sealed),
            std::borrow::Cow::Borrowed(history),
        ));
    }
    let file = parse_build_history_signature(source, package_name)?;
    let mut index = crate::backends::go::GoHistoryIndex::new(package, &file);
    let prefix = replay_build_signature_history(&file, |generation, epoch| {
        index.observe(generation, epoch);
    })?;
    let history = index.finish().map_err(|error| {
        BackendError::Build(format!(
            "cannot plan Go names for `{package_name}`: {error}"
        ))
    })?;
    Ok((
        std::borrow::Cow::Owned((file.version.saturating_sub(1), prefix.sealed())),
        std::borrow::Cow::Owned(history),
    ))
}

fn replay_swift_history_for_build<'a>(
    source: &str,
    package_name: &str,
    namespace: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
) -> BuildHistoryReplay<'a, BuildNameDeltas> {
    if let Some(prepared) = prepared.filter(|prepared| {
        prepared.source == source
            && prepared.file.pkg == package_name
            && prepared.swift_history.contains_key(namespace)
    }) {
        check_build_signature_prefix(&prepared.file, &prepared.prefix)?;
        let history = prepared.swift_history[namespace]
            .as_ref()
            .map_err(|error| {
                BackendError::Build(format!(
                    "cannot plan Swift names for `{package_name}`: {error}"
                ))
            })?;
        return Ok((
            std::borrow::Cow::Borrowed(&prepared.sealed),
            std::borrow::Cow::Borrowed(history),
        ));
    }
    let file = parse_build_history_signature(source, package_name)?;
    let mut index = crate::backends::swift::SwiftHistoryIndex::new(package, &file, namespace);
    let prefix = replay_build_signature_history(&file, |generation, epoch| {
        index.observe(generation, epoch);
    })?;
    let history = index.finish().map_err(|error| {
        BackendError::Build(format!(
            "cannot plan Swift names for `{package_name}`: {error}"
        ))
    })?;
    Ok((
        std::borrow::Cow::Owned((file.version.saturating_sub(1), prefix.sealed())),
        std::borrow::Cow::Owned(history),
    ))
}

fn replay_java_history_for_build<'a>(
    source: &str,
    package_name: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
) -> BuildHistoryReplay<'a, BuildNameDeltas> {
    if let Some((prepared, history)) = prepared.and_then(|candidate| {
        (candidate.source == source && candidate.file.pkg == package_name)
            .then_some(candidate)
            .zip(candidate.java_history.as_ref())
    }) {
        check_build_signature_prefix(&prepared.file, &prepared.prefix)?;
        let history = history.as_ref().map_err(|error| {
            BackendError::Build(format!(
                "cannot plan Java names for `{package_name}`: {error}"
            ))
        })?;
        return Ok((
            std::borrow::Cow::Borrowed(&prepared.sealed),
            std::borrow::Cow::Borrowed(history),
        ));
    }
    let file = parse_build_history_signature(source, package_name)?;
    let mut index = crate::backends::java::JavaHistoryIndex::new(package, &file);
    let prefix = replay_build_signature_history(&file, |generation, epoch| {
        index.observe(generation, epoch);
    })?;
    let history = index.finish().map_err(|error| {
        BackendError::Build(format!(
            "cannot plan Java names for `{package_name}`: {error}"
        ))
    })?;
    Ok((
        std::borrow::Cow::Owned((file.version.saturating_sub(1), prefix.sealed())),
        std::borrow::Cow::Owned(history),
    ))
}

fn replay_python_export_history<'a>(
    sig_content: &str,
    package_name: &str,
    package: &Package<crate::ast::Prime>,
    prepared: Option<&'a PreparedBuildSignature>,
) -> Result<PythonBuildHistory<'a>, BackendError> {
    if let Some((prepared, history)) = prepared.and_then(|candidate| {
        (candidate.source == sig_content && candidate.file.pkg == package_name)
            .then_some(candidate)
            .zip(candidate.python_history.as_ref())
    }) {
        check_build_signature_prefix(&prepared.file, &prepared.prefix)?;
        let (exports, hosts) = history
            .as_ref()
            .map_err(|error| BackendError::Build(error.clone()))?;
        return Ok((
            std::borrow::Cow::Borrowed(exports),
            std::borrow::Cow::Borrowed(hosts),
        ));
    }
    let file = parse_build_history_signature(sig_content, package_name)?;
    let mut history = crate::backends::python::PythonNameHistory::new(package, &file);
    replay_build_signature_history(&file, |generation, epoch| {
        history.observe(generation, epoch);
    })?;
    let (exports, hosts) = history.finish().map_err(BackendError::Build)?;
    Ok((
        std::borrow::Cow::Owned(exports),
        std::borrow::Cow::Owned(hosts),
    ))
}

fn kio_prime_backend(
    cwd: &Path,
    target: &TargetBlock,
    package: &crate::prime::typer::ValidatedPrimePackage,
    emit_cache: &crate::cache::emit::EmitCache,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
    io: TargetIo<'_>,
) -> Result<(), BackendError> {
    let build_start = Instant::now();
    let package_label = build_timing::package_label(package.package());
    let mut out_dir: Option<&str> = None;
    for entry in &target.entries {
        match BuildTarget::KioPrime.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::KioPrime.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    let manifest = package
        .package_file()
        .expect("build requires a package file");
    let package_name = &manifest.entry().package_name;
    let sig_content = io.read_signature(cwd, package_name)?;
    let artifact_key = artifact_key_for_package_if_enabled(
        artifact_cache,
        "kio-prime",
        target,
        package,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "kio-prime",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    // Distinct module paths give each worker a separate file. Each
    // checked Prime module carries the exact nominal owners it needs
    // to render independently.
    let shape_start = Instant::now();
    build_timing::log_package_shape(
        &package_label,
        target,
        "kio-prime",
        "prime",
        "root",
        package.package(),
    );
    let shape_ms = build_timing::elapsed_ms(shape_start);
    let emit_write_start = Instant::now();
    crate::maybe_into_par_iter!(package.modules().collect::<Vec<_>>())
        .map(|(_, entry)| {
            let source = emit_kio_prime_module_cached(entry, emit_cache)?;
            let out_file = target_dir.join(module_file_relpath(&entry.module().path));
            if let Some(parent) = out_file.parent() {
                io.create_dir(parent)?;
            }
            io.write(&target_dir, &out_file, source)
        })
        .collect::<Result<Vec<()>, _>>()?;
    let emit_write_ms = build_timing::elapsed_ms(emit_write_start);

    let package_write_start = Instant::now();
    let source = kio_prime::emit_package_file(manifest);
    let path = target_dir.join(format!("{package_name}.pkg.kio"));
    io.write(&target_dir, &path, source)?;
    if let Some(history) = sig_content {
        let path = target_dir.join(format!("{package_name}.sig.kio"));
        io.write(&target_dir, &path, history)?;
    }
    let package_write_ms = build_timing::elapsed_ms(package_write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "kio-prime",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("shape", shape_ms),
            ("emit_write", emit_write_ms),
            ("package_write", package_write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

fn emit_kio_prime_module_cached(
    module: crate::prime::typer::ValidatedPrimeModule<'_>,
    emit_cache: &crate::cache::emit::EmitCache,
) -> Result<String, BackendError> {
    if !emit_cache.is_enabled() {
        return Ok(kio_prime::emit_module(module));
    }
    #[cfg(test)]
    cache_work_counters::record_prime_emit_serialization();
    let module_bytes = postcard::to_allocvec(module.module())
        .map_err(|e| BackendError::Build(format!("cannot encode kio-prime emit cache key: {e}")))?;
    let module_path = module
        .module()
        .path
        .segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    #[cfg(test)]
    cache_work_counters::record_prime_emit_key();
    let key = crate::cache::emit::EmitCacheKey::new(
        CacheTarget::new("kio-prime"),
        EmitTargetProfileFingerprint::from_bytes(b"target=kio-prime"),
        EmitInputFingerprint::from_parts([module_path.as_bytes(), &module_bytes].as_slice()),
    );
    if let Some(source) = emit_cache.lookup(&key) {
        return Ok(source);
    }
    let source = kio_prime::emit_module(module);
    emit_cache.store(&key, &source);
    Ok(source)
}

fn rust_thread_safety(target: &TargetBlock) -> Result<backends::rust::ThreadSafety, BackendError> {
    let choice = BuildTarget::Rust
        .resolve_choice(target, "thread_safety")
        .map_err(BackendError::Build)?;
    Ok(match choice {
        Some("local") => backends::rust::ThreadSafety::RcLocal,
        Some("send_sync") => backends::rust::ThreadSafety::SendSync,
        _ => unreachable!("the Rust target declares a concrete thread_safety choice"),
    })
}

/// Emit a self-contained Rust crate under the configured output and namespace.
fn rust_backend(
    cwd: &Path,
    target: &TargetBlock,
    workspace: &check::TypedPackageCollection,
    routed: &SharedRoutedPackage,
    artifact_cache: &crate::cache::artifact::ArtifactCache,
) -> Result<(), BackendError> {
    let io = routed.io;
    let build_start = Instant::now();
    let root_package = workspace
        .root_package
        .as_ref()
        .expect("kio build passes skip_ok = false, so the root is always typechecked");
    let package_label = build_timing::package_label(root_package.package());
    let mut out_dir: Option<&str> = None;
    let thread_safety = rust_thread_safety(target)?;
    for entry in &target.entries {
        match BuildTarget::Rust.key(&entry.key) {
            Some("out") => {
                if out_dir.is_some() {
                    return Err(BackendError::Build("duplicate key `out`".to_owned()));
                }
                out_dir = Some(entry.string_value());
            }
            Some("naming" | "baseline" | "output" | "thread_safety") => {}
            _ => {
                return Err(BackendError::Build(
                    BuildTarget::Rust.unknown_key_message(&entry.key),
                ));
            }
        }
    }
    let out =
        out_dir.ok_or_else(|| BackendError::Build("missing required key `out`".to_owned()))?;
    let out_path = Path::new(out);
    if out_path.is_absolute() {
        return Err(BackendError::Build(format!(
            "`out` must be a path relative to the package root, got `{out}`"
        )));
    }
    let NativeNames {
        code: crate_name,
        dependency: native_name,
    } = native_names(target, root_package)?;
    let target_dir = io.destination(cwd.join(out_path))?;
    let owner = crate::output_layout::Owner::target(&package_label, target);
    // The sig is a declared build input — the Rust backend re-emits a
    // removed `host fn` as a `#[deprecated]` trait method from it, so
    // build output is `f(source, sig)`. Fold the verbatim bytes into the
    // cache key (the required invariant in `specs/versioning.md` § The
    // signature artifact) so a sealed sig change on otherwise-fixed
    // source regenerates a different crate rather than serving a stale
    // one. Parse + replay happens after the cache check, on a miss.
    let sig_content = io.read_signature(
        cwd,
        &root_package
            .package_file()
            .expect("kio build validates the root package file before backend dispatch")
            .entry()
            .package_name,
    )?;
    let artifact_key = artifact_key_for_workspace_if_enabled(
        artifact_cache,
        "rust",
        target,
        workspace,
        sig_content.as_deref(),
    );
    let artifact_restore_start = Instant::now();
    let artifact_hit =
        restore_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir, &owner);
    let artifact_restore_ms = build_timing::elapsed_ms(artifact_restore_start);
    if artifact_hit {
        build_timing::log_target(
            &package_label,
            target,
            "rust",
            true,
            &[("artifact_restore", artifact_restore_ms)],
            build_timing::elapsed_ms(build_start),
        );
        return Ok(());
    }
    let prepare_start = Instant::now();
    io.prepare(&target_dir, &owner)?;
    let src_dir = target_dir.join("src");
    io.create_dir(&src_dir)?;
    let prepare_ms = build_timing::elapsed_ms(prepare_start);

    let setup_start = Instant::now();
    let pkg_name = root_package
        .package()
        .package_file()
        .expect("kio build validates the package before dispatch")
        .package_name
        .clone();

    let setup_ms = build_timing::elapsed_ms(setup_start);

    // Root crate (always emitted, scaffolding included). The
    // recover → optimize → route → annotate prefix is backend-agnostic
    // and computed once for the whole build (see `SharedRoutedPackage`);
    // the Rust backend shares the same `Package<Routed>` the JS backend
    // would, reading the derived `Lifetime` off the capability
    // annotations (the `captured_from` captures are internal to the
    // annotation passes). It consumes `Module<Routed>` directly; no
    // unlower round-trip needed.
    let recovered_root = routed.get();

    // Parse + replay the sig (on a cache miss) so the host-trait
    // renderer re-emits the removed env-side host fns as deprecated
    // trait methods. The deprecation window is emitter policy; the Rust
    // backend re-emits every removed host fn the changelog records.
    let mut root_opts = backends::rust::LowerOptions {
        crate_root_prefix: "crate".to_owned(),
        thread_safety,
        sig: None,
    };
    let root_emit_start = Instant::now();
    let root_krate = match sig_content.as_deref() {
        Some(content) => {
            if let Some(prepared) = routed.signature.filter(|prepared| {
                prepared.source == content
                    && prepared.file.pkg == pkg_name
                    && prepared.rust_name_history.is_some()
            }) {
                root_opts.sig = Some(
                    replay_sig_for_build_with_prepared(content, &pkg_name, Some(prepared))?
                        .into_owned(),
                );
                backends::rust::lower_package_with_history(
                    recovered_root,
                    &crate_name,
                    &root_opts,
                    prepared
                        .rust_name_history
                        .as_ref()
                        .expect("checked Rust history"),
                )
            } else {
                let file = crate::pass::parser::parse_signature_file(content, Some(&pkg_name))
                    .map_err(|error| {
                        BackendError::Build(format!(
                            "signature changelog `{pkg_name}.sig.kio` failed to parse: {}",
                            error.diag().1,
                        ))
                    })?;
                backends::rust::lower_package_with_signature_file(
                    recovered_root,
                    &crate_name,
                    &root_opts,
                    &file,
                )
            }
        }
        None => backends::rust::lower_package_with_options(recovered_root, &crate_name, &root_opts),
    }
    .map_err(|error| {
        BackendError::Build(format!(
            "cannot emit crate for package `{pkg_name}`: {error}",
        ))
    })?;

    let root_emit_ms = build_timing::elapsed_ms(root_emit_start);

    let write_start = Instant::now();
    let write = |rel: &str, content: &str| -> Result<(), BackendError> {
        let path = target_dir.join(rel);
        io.write(&target_dir, &path, content)
    };
    if let Some(native_name) = native_name {
        write(
            "Cargo.toml",
            &backends::rust::emit_cargo_toml(&native_name, &crate_name),
        )?;
    }
    write("src/lib.rs", &root_krate.lib_rs)?;
    write("src/host.rs", &root_krate.host_rs)?;
    write("src/shapes.rs", &root_krate.shapes_rs)?;
    // FFI boundary type aliases (`crate::ffi::{env,exp}::<member>::<role>`).
    // Names the Rust type at every env-fn / export-fn boundary slot so a
    // host implementation can reach a shape type by alias rather than
    // re-deriving its mangled spelling. See `backends::rust::emit::emit_ffi_rs`.
    write("src/ffi.rs", &root_krate.ffi_rs)?;
    // The runtime-support file (per `backends::rust`'s Profile
    // `runtime_support: EmbeddedFile { path: "src/__kio_runtime.rs" }`).
    // Same byte content for every emitted crate; holds the
    // `as_any` / `from_any` erase / recover helpers the per-variant
    // emit calls into. Not user-modifiable; overwritten on every
    // build.
    write(
        backends::rust::RUNTIME_SUPPORT_FILE_PATH,
        &root_krate.runtime_rs,
    )?;
    let write_ms = build_timing::elapsed_ms(write_start);

    let artifact_store_start = Instant::now();
    store_cached_artifact(artifact_cache, artifact_key.as_ref(), &target_dir);
    let artifact_store_ms = build_timing::elapsed_ms(artifact_store_start);
    build_timing::log_target(
        &package_label,
        target,
        "rust",
        false,
        &[
            ("artifact_restore", artifact_restore_ms),
            ("prepare", prepare_ms),
            ("setup", setup_ms),
            ("root_emit", root_emit_ms),
            ("write", write_ms),
            ("artifact_store", artifact_store_ms),
        ],
        build_timing::elapsed_ms(build_start),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn options(args: &[&str]) -> Result<BuildOptions, String> {
        parse_options(
            &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>(),
            Operation::Build,
        )
    }

    #[test]
    fn rust_thread_safety_resolves_omission_and_both_explicit_modes() {
        use backends::rust::ThreadSafety::{RcLocal, SendSync};
        for (setting, expected) in [
            ("", RcLocal),
            ("thread_safety local", RcLocal),
            ("thread_safety ((send_sync))", SendSync),
        ] {
            let source = format!(r#"pkg app; build {{ target rust {{ out "out"; {setting} }} }}"#);
            let package = crate::pass::parser::parse_package_file(&source, Some("app")).unwrap();
            let target = &package.build.as_ref().unwrap().targets[0];
            assert_eq!(rust_thread_safety(target).unwrap(), expected);
        }
    }

    #[test]
    fn selected_output_plan_preserves_names_backends_namespaces_and_access_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for (subdir, name, targets) in [
            (
                "a",
                "alpha",
                "target (ts, \"chosen\") { out \"typed space/\"; naming { package \"@acme/custom\" } }; \
                 target ts { out \"unselected/\" }",
            ),
            (
                "b",
                "class",
                "target (python, \"chosen\") { out \"../python view/\" }",
            ),
            ("c", "other", "target (js, \"chosen\") { out \"runtime/\" }"),
        ] {
            let package = root.join(subdir);
            fs::create_dir(&package).unwrap();
            fs::write(
                package.join(format!("{name}.pkg.kio")),
                format!("pkg {name}; build {{ cache (); {targets} }}"),
            )
            .unwrap();
            // Planning inventories this path but must not parse its contents.
            fs::write(package.join("invalid.kio"), "not a Kio module").unwrap();
        }
        let plan = selected_output_plan(&root, "chosen").unwrap();
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].package_root, root.join("a"));
        assert_eq!(plan[0].target, "chosen");
        assert_eq!(plan[0].backend, "ts");
        assert_eq!(plan[0].namespace.as_deref(), Some("alpha"));
        assert_eq!(plan[0].output_dir, root.join("a/typed space"));
        assert_eq!(plan[1].backend, "python");
        assert_eq!(plan[1].namespace.as_deref(), Some("class_"));
        assert_eq!(plan[1].output_dir, root.join("b/../python view"));
        assert_eq!(plan[2].backend, "js");
        assert_eq!(plan[2].namespace, None);
        for row in &plan {
            assert!(!row.output_dir.exists(), "planning must not create outputs");
        }
        let encoded = serde_json::to_string(&plan).unwrap();
        let decoded: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded[0]["namespace"], "alpha");
        assert_eq!(decoded[1]["namespace"], "class_");
        assert_eq!(decoded[2]["namespace"], serde_json::Value::Null);
        assert!(selected_output_plan(&root, "absent").is_err());
        let default_ts = selected_output_plan(&root, "ts").unwrap();
        assert_eq!(default_ts.len(), 1);
        assert_eq!(default_ts[0].namespace.as_deref(), Some("alpha"));
    }

    #[test]
    fn selected_output_plan_derives_sidecar_path_independently_of_dependency_name() {
        let dir = tempfile::tempdir().unwrap();
        for (backend, setting, code_name) in [
            ("ts", "", "alpha"),
            ("ts", r#"; naming { package "@acme/alpha" }"#, "alpha"),
            (
                "python",
                r#"; naming { distribution "acme-alpha" }"#,
                "alpha",
            ),
            ("python", r#"; naming { package "Billing" }"#, "Billing"),
        ] {
            let manifest = dir.path().join("alpha.pkg.kio");
            fs::write(
                manifest,
                format!(r#"pkg alpha; build {{ target {backend} {{ out "out"{setting} }} }}"#),
            )
            .unwrap();
            let plan = selected_output_plan(dir.path(), backend).unwrap();
            assert_eq!(plan[0].namespace.as_deref(), Some(code_name));
        }
    }

    #[test]
    fn selected_output_plan_rejects_conflicts_and_invalid_typed_names() {
        let dir = tempfile::tempdir().unwrap();
        let manifest = dir.path().join("app.pkg.kio");
        for source in [
            r#"pkg app; build { target ts { out "api.kio" } }"#,
            r#"pkg app; build { target ts { out "out"; namespace "old" } }"#,
            r#"pkg app; build { target ts { out "out"; naming { package "@bad" } } }"#,
            r#"pkg app; build { target ts { out "out"; naming { package "a"; package "b" } } }"#,
            r#"pkg app; build { target ts { out "out"; naming { crate "a" } } }"#,
            r#"pkg app; build { target ts { out "out"; out "other" } }"#,
        ] {
            fs::write(&manifest, source).unwrap();
            fs::write(dir.path().join("api.kio"), "mod api;").unwrap();
            assert!(selected_output_plan(dir.path(), "ts").is_err());
            assert_eq!(fs::read_to_string(&manifest).unwrap(), source);
        }
    }

    #[cfg(unix)]
    #[test]
    fn selected_output_plan_keeps_a_leaf_symlink_access_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        fs::create_dir(root.join("actual")).unwrap();
        fs::write(root.join("actual/sentinel"), "untouched").unwrap();
        std::os::unix::fs::symlink(root.join("actual"), root.join("alias")).unwrap();
        fs::write(
            root.join("app.pkg.kio"),
            "pkg app; build { target (ts, \"--help\") { out \"alias\" } }",
        )
        .unwrap();
        let plan = selected_output_plan(&root, "--help").unwrap();
        assert_eq!(plan[0].output_dir, root.join("alias"));
        assert!(root.join("alias").is_symlink());
        assert_eq!(
            fs::read_to_string(root.join("actual/sentinel")).unwrap(),
            "untouched"
        );
    }

    #[test]
    fn named_build_options_apply_interspersed_package_names_globally() {
        let parsed = options(&["--pkg", "a", "b", "--package", "c", "d", "e"]).unwrap();
        assert_eq!(parsed.packages, ["a", "c"]);
        assert_eq!(parsed.targets, ["b", "d", "e"]);
        assert!(!parsed.help);
        let inline = options(&["b", "--package=a", "d", "--pkg=c", "e"]).unwrap();
        assert_eq!(inline.packages, parsed.packages);
        assert_eq!(inline.targets, parsed.targets);
    }

    #[test]
    fn named_build_options_keep_literal_names_after_end_options() {
        let parsed = options(&[
            "--pkg",
            "app",
            "./app",
            "app.pkg.kio",
            "--",
            "--help",
            "--no-cache",
            "--pkg",
            "",
        ])
        .unwrap();
        assert_eq!(parsed.packages, ["app"]);
        assert_eq!(
            parsed.targets,
            ["./app", "app.pkg.kio", "--help", "--no-cache", "--pkg", ""]
        );
        assert!(!parsed.help);
        assert!(!parsed.skip_unsupported);
        assert!(options(&["--target", "web"]).is_err());
        assert!(options(&["--package"]).is_err());
        assert!(options(&["--pkg"]).is_err());
        assert_eq!(options(&["--pkg", "--help"]).unwrap().packages, ["--help"]);
    }

    /// Allocate a fresh empty directory under the OS temp dir so two
    /// concurrent test threads don't trip over each other when writing
    /// `*.pkg.kio` files.
    fn fresh_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = env::temp_dir().join(format!("kio-build-test-{label}-{pid}-{n}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    // ---- find_package_file ---------------------------------------------

    #[test]
    fn find_package_file_missing() {
        let dir = fresh_dir("missing");
        match find_package_file(&dir) {
            Err(PackageFileError::Missing) => {}
            other => panic!("expected Missing, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_package_file_single() {
        let dir = fresh_dir("single");
        let path = dir.join("mypkg.pkg.kio");
        fs::write(&path, "pkg mypkg;\n").unwrap();
        let found = find_package_file(&dir).expect("find Single");
        assert_eq!(found, path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_package_file_multiple_lists_sorted() {
        let dir = fresh_dir("multi");
        let a = dir.join("a.pkg.kio");
        let b = dir.join("b.pkg.kio");
        fs::write(&a, "").unwrap();
        fs::write(&b, "").unwrap();
        match find_package_file(&dir) {
            Err(PackageFileError::Multiple(paths)) => {
                assert_eq!(paths, vec![a, b]); // sorted
            }
            other => panic!("expected Multiple, got {other:?}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }

    // `PackageFileError` doesn't derive `Debug`; provide a manual one
    // for the tests above.
    impl std::fmt::Debug for PackageFileError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                PackageFileError::Missing => write!(f, "Missing"),
                PackageFileError::Multiple(p) => write!(f, "Multiple({p:?})"),
                PackageFileError::Io(e) => write!(f, "Io({e})"),
            }
        }
    }

    // ---- check_unique_ids --------------------------------------------

    fn target(id: &str) -> TargetBlock {
        TargetBlock {
            trailing_trivia: Vec::new(),
            backend: id.to_owned(),
            name: None,
            entries: Vec::new(),
            naming: None,
            span: crate::span::Span { start: 0, end: 0 },
            leading_trivia: Vec::new(),
        }
    }

    #[test]
    fn native_build_defaults_preserve_only_portable_device_stems() {
        for (backend, code, dependency) in [
            ("js", "con_", "con_"),
            ("ts", "con_", "con_"),
            ("rust", "con", "con"),
            ("go", "con", "con_"),
            ("python", "con_", "con-package"),
            ("java", "con_", "con_"),
            ("swift", "Con_", "Con"),
            ("haskell", "Con_", "con-package"),
        ] {
            let names = NativeNames::resolve(&target(backend), "con")
                .unwrap()
                .unwrap();
            assert_eq!(names.code, code, "{backend}");
            assert_eq!(names.dependency.as_deref(), Some(dependency), "{backend}");
        }
    }

    #[cfg(feature = "surface")]
    const SEALED_RETAINED_HOST_SIG: &str = r#"sig app v(3);
v(1) {
  nonbreaking {
    add {
      mod api {
        host type H role(i32);
        host fn old(value: H) -> H;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.old;

    }
  }
}
"#;

    #[cfg(feature = "surface")]
    const OPEN_HOST_REMOVAL_SIG: &str = r#"sig app v(2);
v(1) {
  nonbreaking {
    add {
      mod api {
        host type H role(i32);
        host fn old(value: H) -> H;
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.old;

    }
  }
}
"#;

    #[cfg(feature = "surface")]
    const SEALED_RETAINED_CARRIER_SIG: &str = r#"sig app v(3);
v(1) {
  nonbreaking {
    add {
      mod api {
        host type Box[A];
        host type Unused[A];
        type { Token[A]: A { pub mk; get; }; };
        host fn old(value: Box[Token[.]]) -> Box[Token[.]];
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.Box;
        api.Unused;
        api.Token;
        api.old;

    }
  }
}
"#;

    #[cfg(feature = "surface")]
    const OPEN_RETAINED_CARRIER_SIG: &str = r#"sig app v(2);
v(1) {
  nonbreaking {
    add {
      mod api {
        host type Box[A];
        host type Unused[A];
        type { Token[A]: A { pub mk; get; }; };
        host fn old(value: Box[Token[.]]) -> Box[Token[.]];
      }
    }
  }
}
v(2) {
  nonbreaking {
    remove {

        api.Box;
        api.Unused;
        api.Token;
        api.old;

    }
  }
}
"#;

    #[cfg(feature = "surface")]
    fn typed_go_workspace(dir: &Path) -> (check::TypedPackageCollection, TargetBlock) {
        fs::write(
            dir.join("app.pkg.kio"),
            "pkg app;
build {
cache ();
target go {
out \"out/go/\";
}
}
bridge { api; }
",
        )
        .expect("write package file");
        fs::write(
            dir.join("api.kio"),
            "mod api;
pub fn unit() -> . { () }
",
        )
        .expect("write module");

        let mut diagnostics = String::new();
        let workspace =
            match check::compile_workspace_at_buffered(dir, false, false, &mut diagnostics) {
                Ok(workspace) => workspace,
                Err(code) => panic!("minimal Go workspace failed with {code:?}: {}", diagnostics),
            };
        let target = workspace
            .root_package
            .as_ref()
            .and_then(|package| package.package_file())
            .and_then(|entry| entry.package_file().build.as_ref())
            .and_then(|build| build.targets.iter().find(|target| target.name() == "go"))
            .cloned()
            .expect("Go target");
        (workspace, target)
    }

    #[cfg(feature = "surface")]
    fn typed_python_workspace(dir: &Path) -> (check::TypedPackageCollection, TargetBlock) {
        fs::write(
            dir.join("app.pkg.kio"),
            "pkg app;
build {
cache ();
target python {
out \"out/python/\";
}
}
bridge { api; }
",
        )
        .expect("write package file");
        fs::write(
            dir.join("api.kio"),
            "mod api;
pub fn unit() -> . { () }
",
        )
        .expect("write module");

        let mut diagnostics = String::new();
        let workspace =
            match check::compile_workspace_at_buffered(dir, false, false, &mut diagnostics) {
                Ok(workspace) => workspace,
                Err(code) => {
                    panic!("minimal Python workspace failed with {code:?}: {diagnostics}")
                }
            };
        let target = workspace
            .root_package
            .as_ref()
            .and_then(|package| package.package_file())
            .and_then(|entry| entry.package_file().build.as_ref())
            .and_then(|build| {
                build
                    .targets
                    .iter()
                    .find(|target| target.name() == "python")
            })
            .cloned()
            .expect("Python target");
        (workspace, target)
    }

    #[cfg(feature = "surface")]
    fn typed_carrier_workspace(
        dir: &Path,
        backend: &str,
    ) -> (check::TypedPackageCollection, TargetBlock) {
        fs::write(
            dir.join("app.pkg.kio"),
            format!(
                "pkg app;
build {{
cache ();
target {backend} {{
out \"out/{backend}/\";
}}
}}
bridge {{ api; }}
"
            ),
        )
        .expect("write retained-carrier package file");
        fs::write(
            dir.join("api.kio"),
            "mod api;
pub fn unit() -> . { () }
",
        )
        .expect("write retained-carrier module");

        let mut diagnostics = String::new();
        let workspace =
            match check::compile_workspace_at_buffered(dir, false, false, &mut diagnostics) {
                Ok(workspace) => workspace,
                Err(code) => {
                    panic!("minimal {backend} workspace failed with {code:?}: {diagnostics}")
                }
            };
        let target = workspace
            .root_package
            .as_ref()
            .and_then(|package| package.package_file())
            .and_then(|entry| entry.package_file().build.as_ref())
            .and_then(|build| build.targets.iter().find(|target| target.name() == backend))
            .cloned()
            .unwrap_or_else(|| panic!("{backend} target"));
        (workspace, target)
    }

    #[cfg(feature = "surface")]
    #[track_caller]
    fn expect_backend_build(backend: &str, result: Result<(), BackendError>) {
        result.unwrap_or_else(|error| panic!("{backend} build failed: {error:?}"));
    }

    #[cfg(feature = "surface")]
    #[track_caller]
    fn expect_build_error<T>(result: Result<T, BackendError>, unexpected_success: &str) -> String {
        match result {
            Err(BackendError::Build(message)) => message,
            Err(error) => panic!("expected Build, got {error:?}"),
            Ok(_) => panic!("{unexpected_success}"),
        }
    }

    #[cfg(feature = "surface")]
    fn go_artifact_bytes(dir: &Path) -> Vec<u8> {
        let mut bytes = Vec::new();
        for file in ["pkg.go", "host.go", "shapes.go", "ffi.go"] {
            bytes.extend(fs::read(dir.join("out/go").join(file)).expect("read Go artifact"));
        }
        bytes
    }

    #[cfg(feature = "surface")]
    fn python_artifact_bytes(dir: &Path) -> Vec<u8> {
        fn append_tree(root: &Path, path: &Path, bytes: &mut Vec<u8>) {
            let mut entries = fs::read_dir(path)
                .expect("read Python artifact directory")
                .map(|entry| entry.expect("read Python artifact entry"))
                .collect::<Vec<_>>();
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                let path = entry.path();
                if entry.file_name() == "cache_witness" {
                    continue;
                }
                if entry.file_type().expect("stat Python artifact").is_dir() {
                    append_tree(root, &path, bytes);
                } else {
                    let relative = path.strip_prefix(root).expect("relative Python artifact");
                    bytes.extend(relative.as_os_str().as_encoded_bytes());
                    bytes.push(0);
                    bytes.extend(fs::read(&path).expect("read Python artifact"));
                    bytes.push(0xff);
                }
            }
        }

        let root = dir.join("out/python");
        let mut bytes = Vec::new();
        append_tree(&root, &root, &mut bytes);
        bytes
    }

    #[cfg(feature = "surface")]
    fn ts_artifacts(dir: &Path) -> (Vec<u8>, String) {
        let out = dir.join("out/ts");
        (
            fs::read(out.join("app.js")).expect("read TypeScript runtime"),
            fs::read_to_string(out.join("app.d.ts")).expect("read TypeScript declarations"),
        )
    }

    #[cfg(feature = "surface")]
    fn swift_artifacts(dir: &Path) -> (String, String, String, String) {
        let out = dir.join("out/swift");
        (
            fs::read_to_string(out.join("host.swift")).expect("read Swift host"),
            fs::read_to_string(out.join("pkg.swift")).expect("read Swift package"),
            fs::read_to_string(out.join("ffi.swift")).expect("read Swift FFI aliases"),
            fs::read_to_string(out.join("shapes.swift")).expect("read Swift shapes"),
        )
    }

    #[test]
    fn unique_ids_accepts_distinct_ids() {
        let bf = BuildBlock {
            leading_trivia: Vec::new(),
            trailing_trivia: Vec::new(),
            cache: None,
            docs: None,
            targets: vec![target("js"), target("kio-prime")],
            span: crate::span::Span { start: 0, end: 0 },
        };
        check_unique_ids(&bf).expect("distinct ids should pass");
    }

    #[test]
    fn unique_ids_rejects_duplicates() {
        let bf = BuildBlock {
            leading_trivia: Vec::new(),
            trailing_trivia: Vec::new(),
            cache: None,
            docs: None,
            targets: vec![target("js"), target("kio-prime"), target("js")],
            span: crate::span::Span { start: 0, end: 0 },
        };
        let err = check_unique_ids(&bf).expect_err("duplicate id should fail");
        assert!(err.contains("duplicate target name"), "got: {err}");
        assert!(err.contains("`js`"), "should name the offender: {err}");
    }

    // ---- signature replay and artifact identity ---------------------

    #[test]
    fn named_targets_are_unique_by_name_not_backend() {
        for (source, valid) in [
            (
                r#"target js {}; target (js, "web") {}; target (js, "worker") {}"#,
                true,
            ),
            (r#"target js {}; target (rust, "js") {}"#, false),
            (r#"target (js, "web") {}; target (rust, "web") {}"#, false),
        ] {
            let build = crate::pass::parser::parse_build_block_body(source).unwrap();
            assert_eq!(check_unique_ids(&build).is_ok(), valid, "{source}");
        }
    }

    #[cfg(feature = "surface")]
    #[test]
    fn go_build_replays_only_sealed_retained_root_after_artifact_miss() {
        let dir = fresh_dir("go-sig-replay");
        let (workspace, target) = typed_go_workspace(&dir);
        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);
        let artifact_cache = crate::cache::artifact::ArtifactCache::disabled();

        go_backend(&dir, &target, &workspace, &routed, &artifact_cache)
            .expect("Go build should succeed");
        let without_signature = go_artifact_bytes(&dir);

        fs::write(dir.join("app.sig.kio"), OPEN_HOST_REMOVAL_SIG)
            .expect("write open-draft signature");
        go_backend(&dir, &target, &workspace, &routed, &artifact_cache)
            .expect("Go build should succeed");
        let with_open_draft = go_artifact_bytes(&dir);
        assert_eq!(
            without_signature, with_open_draft,
            "an open-draft retirement must not reach the emitted Go facade"
        );

        fs::write(dir.join("app.sig.kio"), SEALED_RETAINED_HOST_SIG)
            .expect("write retained signature");
        go_backend(&dir, &target, &workspace, &routed, &artifact_cache)
            .expect("Go build should succeed");
        let with_retained_root = go_artifact_bytes(&dir);
        assert_ne!(
            without_signature, with_retained_root,
            "the replayed retained host root must reach the emitted Go facade"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    fn prepare_build_signature_for_targets(
        package: &Package<crate::ast::Prime>,
        cwd: &Path,
        namespaces: &std::collections::BTreeSet<String>,
        swift_namespaces: &std::collections::BTreeSet<String>,
        backends: &[BuildTarget],
    ) -> Option<PreparedBuildSignature> {
        let package_name = &package.package_file()?.package_name;
        let source = read_sig_content(cwd, package_name).ok()??;
        prepare_build_signature_from_source(package, source, namespaces, swift_namespaces, backends)
    }

    #[cfg(feature = "surface")]
    #[test]
    fn multiple_targets_share_the_validated_signature_prefix() {
        let dir = fresh_dir("shared-sig-prefix");
        let (workspace, _) = typed_python_workspace(&dir);
        let source = "sig app v(2);
v(1) { nonbreaking { add { mod api { pub fn lost(); } } } }";
        fs::write(dir.join("app.sig.kio"), source).expect("write signature");
        let root = workspace.root_package.as_ref().expect("typed root");
        let prepared = prepare_build_signature_for_targets(
            root.package(),
            &dir,
            &Default::default(),
            &Default::default(),
            &[BuildTarget::Go, BuildTarget::Python],
        )
        .expect("validated prefix");
        let first = replay_sig_for_build_with_prepared(source, "app", Some(&prepared))
            .unwrap_or_else(|_| panic!("valid signature should replay"));
        let second = replay_sig_for_build_with_prepared(source, "app", Some(&prepared))
            .unwrap_or_else(|_| panic!("valid signature should replay"));
        assert!(matches!(first, std::borrow::Cow::Borrowed(_)));
        assert!(std::ptr::eq(first.as_ref(), second.as_ref()));
        let changed = format!("{source}\nv(2) {{ breaking {{ remove {{ api.ghost; }} }} }}");
        let error = replay_sig_for_build_with_prepared(&changed, "app", Some(&prepared));
        assert!(
            matches!(error, Err(BackendError::Build(message)) if message.contains("never added"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn go_history_reuses_checked_prefix_and_revalidates_changed_bytes() {
        let dir = fresh_dir("go-history-prefix");
        let (workspace, _) = typed_go_workspace(&dir);
        let source = "sig app v(2);\nv(1) { nonbreaking { add { mod api { pub fn lost(); } } } }";
        fs::write(dir.join("app.sig.kio"), source).expect("write signature");
        let root = workspace.root_package.as_ref().expect("typed root");
        let prepared = prepare_build_signature_for_targets(
            root.package(),
            &dir,
            &Default::default(),
            &Default::default(),
            &[BuildTarget::Go],
        )
        .expect("checked Go prefix");
        let (sealed, history) =
            replay_go_history_for_build(source, "app", root.package(), Some(&prepared))
                .unwrap_or_else(|_| panic!("reuse checked Go history"));
        assert!(matches!(sealed, std::borrow::Cow::Borrowed(_)));
        assert!(matches!(history, std::borrow::Cow::Borrowed(_)));
        let changed = format!("{source}\nv(2) {{ breaking {{ remove {{ api.ghost; }} }} }}");
        let error = replay_go_history_for_build(&changed, "app", root.package(), Some(&prepared));
        assert!(
            matches!(error, Err(BackendError::Build(message)) if message.contains("never added"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn python_prefix_reuse_preserves_advisory_and_invalid_draft_error() {
        let dir = fresh_dir("python-sig-advisory-prefix");
        let (workspace, target) = typed_python_workspace(&dir);
        let source = "sig app v(2);
v(1) { nonbreaking { add { mod api { pub fn lost(); } } } }
v(2) { breaking { remove { api.ghost; } } }";
        fs::write(dir.join("app.sig.kio"), source).expect("write invalid draft");
        let root = workspace.root_package.as_ref().expect("typed root");
        let prepared = prepare_build_signature_for_targets(
            root.package(),
            &dir,
            &Default::default(),
            &Default::default(),
            &[BuildTarget::Python],
        )
        .expect("valid sealed prefix");
        let mut old_advisory = String::new();
        let mut reused_advisory = String::new();
        crate::cmd::sig::warn_if_unrecorded_breaking_buffered(
            root.package(),
            &dir,
            &mut old_advisory,
        );
        crate::cmd::sig::write_breaking_advisory(
            crate::cmd::sig::unrecorded_breaking_for_existing(
                root.package(),
                &prepared.file,
                Some(&prepared.prefix),
            ),
            &WarningPolicy::default(),
            &mut reused_advisory,
        );
        assert!(
            old_advisory.contains("warning[unrecorded-signature-break]:"),
            "the advisory must actually fire"
        );
        assert_eq!(old_advisory, reused_advisory);
        let cache = crate::cache::enriched::EnrichedCache::disabled();
        let label = build_timing::package_label(root.package());
        let routed = SharedRoutedPackage::new(root, &cache, &label);
        let err = python_backend(
            &dir,
            &target,
            &workspace,
            &routed,
            &crate::cache::artifact::ArtifactCache::disabled(),
            Some(&prepared),
        );
        assert!(
            matches!(err, Err(BackendError::Build(message)) if message.contains("never added"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn python_build_omits_sealed_retained_history_after_artifact_miss() {
        let dir = fresh_dir("python-sig-replay");
        let (workspace, target) = typed_python_workspace(&dir);
        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);
        let artifact_cache = crate::cache::artifact::ArtifactCache::disabled();

        python_backend(&dir, &target, &workspace, &routed, &artifact_cache, None)
            .expect("Python build should succeed");
        assert!(dir.join("out/python/src/app/__init__.py").is_file());
        assert!(dir.join("out/python/src/app/__init__.pyi").is_file());
        assert!(dir.join("out/python/src/app/_kio_stub_0000.pyi").is_file());
        assert!(!dir.join("out/python/app.py").exists());
        assert!(dir.join("out/python/pyproject.toml").is_file());
        assert!(dir.join("out/python/src/kio_static/py.typed").is_file());
        let without_signature = python_artifact_bytes(&dir);
        let stale_shard = dir.join("out/python/src/app/_kio_stub_9999.pyi");
        fs::write(&stale_shard, "obsolete shard\n").expect("write stale Python stub shard");
        let sibling_witness = dir.join("out/user-owned-witness");
        fs::write(&sibling_witness, "outside the Python target\n")
            .expect("write sibling output witness");

        fs::write(dir.join("app.sig.kio"), OPEN_HOST_REMOVAL_SIG)
            .expect("write open-draft signature");
        python_backend(&dir, &target, &workspace, &routed, &artifact_cache, None)
            .expect("Python build should succeed");
        assert!(
            !stale_shard.exists(),
            "Python build retained an obsolete stub shard"
        );
        assert_eq!(
            fs::read_to_string(&sibling_witness).expect("read sibling output witness"),
            "outside the Python target\n",
            "Python stale-artifact cleanup reached outside its target directory"
        );
        let with_open_draft = python_artifact_bytes(&dir);
        assert_eq!(
            without_signature, with_open_draft,
            "an open-draft retirement must not reach the emitted Python facade"
        );
        fs::write(
            dir.join("out/python/cache_witness"),
            "same live-only artifact\n",
        )
        .expect("add Python cache witness");
        let artifact_cache = crate::cache::artifact::ArtifactCache::open(dir.join("cache"))
            .expect("open Python artifact cache");
        let live_only_key = artifact_key_for_workspace("python", &target, &workspace, None);
        artifact_cache.store(&live_only_key, &dir.join("out/python"));

        fs::write(dir.join("app.sig.kio"), SEALED_RETAINED_HOST_SIG)
            .expect("write retained signature");
        python_backend(&dir, &target, &workspace, &routed, &artifact_cache, None)
            .expect("Python build should succeed");
        let with_retained_root = python_artifact_bytes(&dir);
        assert_eq!(
            without_signature, with_retained_root,
            "sealed retained history must not change live-only Python artifacts"
        );
        assert!(
            !dir.join("out/python/cache_witness").exists(),
            "a different signature must not reuse a stale Python name map"
        );
        fs::write(
            dir.join("out/python/cache_witness"),
            "history-specific artifact\n",
        )
        .expect("write warm-cache witness");
        let history_key = artifact_key_for_workspace(
            "python",
            &target,
            &workspace,
            Some(SEALED_RETAINED_HOST_SIG),
        );
        let warm_cache = crate::cache::artifact::ArtifactCache::open(dir.join("warm-cache"))
            .expect("open fresh Python warm cache");
        warm_cache.store(&history_key, &dir.join("out/python"));
        python_backend(&dir, &target, &workspace, &routed, &warm_cache, None)
            .expect("Python build should succeed");
        assert_eq!(
            fs::read_to_string(dir.join("out/python/cache_witness"))
                .expect("unchanged validated history reuses its artifact"),
            "history-specific artifact\n"
        );

        fs::write(dir.join("app.sig.kio"), "sig app v(1)\n")
            .expect("write malformed changed signature");
        let err = expect_build_error(
            python_backend(&dir, &target, &workspace, &routed, &artifact_cache, None),
            "malformed signature incorrectly accepted a Python cache hit",
        );
        assert!(err.contains("failed to parse"), "got: {err}");

        fs::write(
            dir.join("app.sig.kio"),
            "sig app v(2);
v(1) {
  breaking {
    remove {

        api.ghost;

    }
  }
}
",
        )
        .expect("write replay-incoherent changed signature");
        let err = expect_build_error(
            python_backend(&dir, &target, &workspace, &routed, &artifact_cache, None),
            "incoherent signature incorrectly accepted a Python cache hit",
        );
        assert!(err.contains("failed to replay"), "got: {err}");
        assert!(err.contains("never added"), "got: {err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn ts_build_replays_carriers_without_changing_the_js_runtime() {
        let dir = fresh_dir("ts-retained-carriers");
        let (workspace, target) = typed_carrier_workspace(&dir, "ts");
        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);
        let emit_cache = crate::cache::emit::EmitCache::disabled();
        let artifact_cache = crate::cache::artifact::ArtifactCache::disabled();

        expect_backend_build(
            "TypeScript",
            ts_backend(
                &dir,
                &target,
                &workspace,
                &routed,
                &emit_cache,
                &artifact_cache,
            ),
        );
        let without_signature = ts_artifacts(&dir);

        fs::write(dir.join("app.sig.kio"), OPEN_RETAINED_CARRIER_SIG)
            .expect("write open retained-carrier signature");
        expect_backend_build(
            "TypeScript",
            ts_backend(
                &dir,
                &target,
                &workspace,
                &routed,
                &emit_cache,
                &artifact_cache,
            ),
        );
        let with_open_draft = ts_artifacts(&dir);
        assert_eq!(without_signature, with_open_draft);

        fs::write(dir.join("app.sig.kio"), SEALED_RETAINED_CARRIER_SIG)
            .expect("write sealed retained-carrier signature");
        expect_backend_build(
            "TypeScript",
            ts_backend(
                &dir,
                &target,
                &workspace,
                &routed,
                &emit_cache,
                &artifact_cache,
            ),
        );
        let with_retained = ts_artifacts(&dir);
        assert_eq!(without_signature.0, with_retained.0);
        assert_ne!(without_signature.1, with_retained.1);
        assert!(with_retained.1.contains("readonly Box?: AppTypeLambda<"));
        assert!(
            with_retained
                .1
                .contains("/** @deprecated Host type `api.Box` was removed at v(2). */")
        );
        assert!(with_retained.1.contains("declare class __KioOpaque_"));
        assert!(
            with_retained.1.contains(
                "/** @deprecated Retained only for host declarations removed at v(2). */"
            )
        );
        assert!(!with_retained.1.contains("Unused"));
        assert!(with_retained.1.contains("readonly old?:"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn swift_build_replays_retained_source_facade_without_package_callable_reemission() {
        let dir = fresh_dir("swift-retained-carriers");
        let (workspace, target) = typed_carrier_workspace(&dir, "swift");
        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);
        let artifact_cache = crate::cache::artifact::ArtifactCache::disabled();

        expect_backend_build(
            "Swift",
            swift_backend(&dir, &target, &workspace, &routed, &artifact_cache),
        );
        let without_signature = swift_artifacts(&dir);

        fs::write(dir.join("app.sig.kio"), OPEN_RETAINED_CARRIER_SIG)
            .expect("write open retained-carrier signature");
        expect_backend_build(
            "Swift",
            swift_backend(&dir, &target, &workspace, &routed, &artifact_cache),
        );
        let with_open_draft = swift_artifacts(&dir);
        assert_eq!(without_signature, with_open_draft);

        fs::write(dir.join("app.sig.kio"), SEALED_RETAINED_CARRIER_SIG)
            .expect("write sealed retained-carrier signature");
        expect_backend_build(
            "Swift",
            swift_backend(&dir, &target, &workspace, &routed, &artifact_cache),
        );
        let with_retained = swift_artifacts(&dir);
        assert_ne!(without_signature.0, with_retained.0);
        assert_eq!(without_signature.1, with_retained.1);
        assert_ne!(without_signature.2, with_retained.2);
        assert_ne!(without_signature.3, with_retained.3);
        assert!(with_retained.2.contains(
            "public typealias Box<T0> = App::KioApply1<App::KioNative<App::AppTypeConstructors.Api.BoxConstructor>, T0>"
        ));
        assert!(with_retained.2.contains(
            "public typealias BoxConstructor = App::KioNative<App::AppTypeConstructors.Api.BoxConstructor>"
        ));
        assert!(
            with_retained
                .3
                .contains("public typealias Token<T0> = App::KioApply1<TokenConstructor, T0>")
        );
        assert!(with_retained.2.contains(
            "@available(*, deprecated, message: \"Kio host type `api.Box` is retained only for removed host declarations from contract v2\")\n    public typealias Box<T0>"
        ));
        assert!(with_retained.3.contains(
            "@available(*, deprecated, message: \"Kio newtype `api.Token` is retained only for removed host declarations from contract v2\")\n    public typealias Token<T0>"
        ));
        assert!(!with_retained.3.contains("Unused"));
        let old_message = "Kio host fn `api.old` was removed at contract v2";
        let old_attribute = format!("@available(*, deprecated, message: \"{old_message}\")");
        let host = &with_retained.0;
        let pkg = &with_retained.1;
        let ffi = &with_retained.2;
        let shapes = &with_retained.3;
        assert_eq!(host.matches(&old_attribute).count(), 2);
        assert!(host.contains(&format!(
            "public protocol Host {{\n\t\t\tassociatedtype Root: AppHost\n\t\t\t{old_attribute}\n\t\t\tfunc old(_ value:"
        )));
        assert!(host.contains(&format!(
            "public extension AppCapabilities.Api.Host {{\n\t{old_attribute}\n\tfunc old(_ value:"
        )));
        assert!(host.contains(&format!("fatalError(\"{old_message}\")")));
        assert!(!host.contains("func api__old("));
        let packed = "App::Package<Root>.Api.Box<App::Package<Root>.Api.Token<App::KioUnit>>";
        assert!(host.contains(&format!("func old(_ value: {packed}) -> {packed}")));
        assert!(!ffi.contains("public typealias Old"));
        assert!(!ffi.contains("public typealias Env_"));
        assert!(!pkg.contains("func old("));
        assert!(!pkg.contains("api__old"));
        assert!(!pkg.contains("Token"));
        assert!(
            !ffi.lines()
                .any(|line| line.contains("Exp_") && line.contains("Token"))
        );
        assert!(!ffi.contains("extension Package.Api.TokenConstructor:"));
        assert!(!shapes.lines().chain(ffi.lines()).any(|line| {
            line.contains("TokenConstructor")
                && (line.contains("public init") || line.contains("public func value"))
        }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn build_signature_replay_excludes_the_open_draft() {
        let (version, replayed) = replay_sig_for_build(OPEN_HOST_REMOVAL_SIG, "app")
            .expect("signature replay should succeed");

        assert_eq!(
            version, 1,
            "compatibility emission observes the last sealed generation"
        );
        assert!(
            replayed.removed.is_empty(),
            "an open-draft removal must not enter a compatibility facade"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn build_signature_replay_rejects_an_invalid_fresh_kio_artifact() {
        let malformed = r#"sig app v(2);
v(1) {
  with { mod api {
    pub rec type { Bad: (Bad -> .) { pub mk; pub get; }; };
  } };
  nonbreaking { add { api.Bad; } }
}
"#;
        let message = expect_build_error(
            replay_sig_for_build(malformed, "app"),
            "build accepted a malformed sealed signature before projection",
        );
        assert!(message.contains("failed to replay"), "got: {message}");
        assert!(message.contains("strictly positive"), "got: {message}");
    }

    #[cfg(feature = "surface")]
    #[test]
    fn malformed_go_signature_fails_on_artifact_miss() {
        let dir = fresh_dir("go-sig-miss");
        let (workspace, target) = typed_go_workspace(&dir);
        fs::write(dir.join("app.sig.kio"), "sig app v(1)\n").expect("write malformed signature");
        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);

        let err = expect_build_error(
            go_backend(
                &dir,
                &target,
                &workspace,
                &routed,
                &crate::cache::artifact::ArtifactCache::disabled(),
            ),
            "malformed signature unexpectedly built",
        );
        assert!(err.contains("failed to parse"), "got: {err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn go_artifact_hit_does_not_replay_signature() {
        let dir = fresh_dir("go-sig-hit");
        let (workspace, target) = typed_go_workspace(&dir);
        let malformed = "sig app v(1)\n";
        fs::write(dir.join("app.sig.kio"), malformed).expect("write malformed signature");

        let artifact_cache = crate::cache::artifact::ArtifactCache::open(dir.join("cache"))
            .expect("open artifact cache");
        let key = artifact_key_for_workspace("go", &target, &workspace, Some(malformed));
        let target_dir = dir.join("out/go");
        fs::create_dir_all(&target_dir).expect("create cached artifact");
        fs::write(target_dir.join("cached"), "hit\n").expect("write cached artifact");
        artifact_cache.store(&key, &target_dir);
        fs::remove_dir_all(&target_dir).expect("remove source artifact");

        let root = workspace.root_package.as_ref().expect("typed root");
        let label = build_timing::package_label(root.package());
        let enriched_cache = crate::cache::enriched::EnrichedCache::disabled();
        let routed = SharedRoutedPackage::new(root, &enriched_cache, &label);
        go_backend(&dir, &target, &workspace, &routed, &artifact_cache)
            .expect("Go build should succeed");

        assert_eq!(
            fs::read_to_string(target_dir.join("cached")).expect("restored cached artifact"),
            "hit\n"
        );
        assert!(
            routed.routed.get().is_none(),
            "an artifact hit must return before routing and signature replay"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn disabled_artifact_cache_skips_key_and_prime_render_work() {
        let dir = fresh_dir("disabled-artifact-work");
        let (workspace, target) = typed_go_workspace(&dir);
        let disabled = crate::cache::artifact::ArtifactCache::disabled();

        cache_work_counters::reset();
        let disabled_key = artifact_key_for_workspace_if_enabled(
            &disabled,
            "go",
            &target,
            &workspace,
            Some("sig app v(1);\n"),
        );
        assert!(disabled_key.is_none());
        assert_eq!(
            cache_work_counters::snapshot(),
            cache_work_counters::Counts::default()
        );

        let active = crate::cache::artifact::ArtifactCache::open(dir.join("cache-artifact"))
            .expect("open artifact cache");
        cache_work_counters::reset();
        let active_key = artifact_key_for_workspace_if_enabled(
            &active,
            "go",
            &target,
            &workspace,
            Some("sig app v(1);\n"),
        );
        assert!(active_key.is_some());
        let counts = cache_work_counters::snapshot();
        assert_eq!(counts.artifact_keys, 1);
        assert_eq!(counts.artifact_renders, 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn disabled_kio_prime_emit_cache_skips_serialization_and_key_work() {
        let dir = fresh_dir("disabled-prime-emit-work");
        let (workspace, _) = typed_go_workspace(&dir);
        let package = workspace.root_package.as_ref().expect("typed root package");
        let (_, entry) = package.modules().next().expect("one module");
        let expected = kio_prime::emit_module(entry);
        let disabled = crate::cache::emit::EmitCache::disabled();

        cache_work_counters::reset();
        let disabled_output = emit_kio_prime_module_cached(entry, &disabled)
            .expect("disabled-cache emit should succeed");
        assert_eq!(disabled_output, expected);
        assert_eq!(
            cache_work_counters::snapshot(),
            cache_work_counters::Counts::default()
        );

        let active =
            crate::cache::emit::EmitCache::open(dir.join("cache-emit")).expect("open emit cache");
        cache_work_counters::reset();
        let active_output =
            emit_kio_prime_module_cached(entry, &active).expect("active-cache emit should succeed");
        assert_eq!(active_output, expected);
        let counts = cache_work_counters::snapshot();
        assert_eq!(counts.prime_emit_serializations, 1);
        assert_eq!(counts.prime_emit_keys, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn artifact_profiles_include_resolved_baselines() {
        let build = crate::pass::parser::parse_build_block_body(
            r#"
            target js { out "out/js" };
            target js { out "out/js"; baseline ((es2020)) };
            target js { out "out/js"; baseline latest };
            target js { out "out/js"; baseline es2020 };
            target ts { out "out/ts"; baseline v5_0 };
            target kio-prime { out "out/prime" }
            "#,
        )
        .unwrap();
        for target in &build.targets[..4] {
            assert!(artifact_target_profile(target).contains("resolved-baseline=Some(\"es2020\")"));
            assert_eq!(javascript_runtime_baseline(target), "es2020");
        }
        assert!(
            artifact_target_profile(&build.targets[4]).contains("resolved-baseline=Some(\"v5_0\")")
        );
        assert_eq!(javascript_runtime_baseline(&build.targets[4]), "es2020");
        assert!(artifact_target_profile(&build.targets[5]).contains("resolved-baseline=None"));
    }

    #[test]
    fn named_target_profiles_partition_artifact_cache_entries() {
        let dir = fresh_dir("named-artifact-key");
        let package: Package<crate::ast::Prime> =
            Package::build(&dir, Vec::new(), None).expect("build empty package");
        let package = crate::prime::typer::check_package(&package).expect("validate empty package");
        let build = crate::pass::parser::parse_build_block_body(
            r#"
            target (js, "web") { out "out/web"; naming { package "app" } };
            target (js, "worker") { out "out/worker"; naming { package "app" } };
            target (js, "web") { out "out/web"; naming { package "changed" } }
        "#,
        )
        .unwrap();
        let keys: Vec<_> = build
            .targets
            .iter()
            .map(|target| artifact_key_for_package(&target.backend, target, &package, None))
            .collect();
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[0], keys[2]);
        let mut other_backend = build.targets[0].clone();
        other_backend.backend = "ts".to_owned();
        assert_ne!(
            keys[0],
            artifact_key_for_package("ts", &other_backend, &package, None)
        );
        assert_eq!(
            keys[0],
            artifact_key_for_package("js", &build.targets[0], &package, None)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signature_content_partitions_artifact_cache_entries() {
        let dir = fresh_dir("sig-artifact-key");
        let package: Package<crate::ast::Prime> =
            Package::build(&dir, Vec::new(), None).expect("build empty package");
        let package = crate::prime::typer::check_package(&package).expect("validate empty package");
        let target = target("go");
        let first = artifact_key_for_package("go", &target, &package, Some("sig app v(1);\n"));
        let second = artifact_key_for_package("go", &target, &package, Some("sig app v(2);\n"));
        assert_ne!(first, second);

        let cache = crate::cache::artifact::ArtifactCache::open(dir.join("cache"))
            .expect("open artifact cache");
        let emitted = dir.join("emitted");
        fs::create_dir_all(&emitted).expect("create emitted tree");
        fs::write(emitted.join("pkg.go"), "package app\n").expect("write emitted tree");
        cache.store(&first, &emitted);

        assert!(
            !cache.restore(&second, &dir.join("wrong-signature")),
            "a different signature must not restore the first artifact"
        );
        assert!(cache.restore(&first, &dir.join("matching-signature")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "surface")]
    #[test]
    fn swift_artifact_labels_follow_checked_callable_binders() {
        let dir = fresh_dir("swift-method-type-name-cache");
        fs::write(
            dir.join("app.pkg.kio"),
            "pkg app; build { cache (); target (swift, \"apple\") { out \"out/swift/\"; } } bridge { api; }",
        )
        .expect("write package file");
        let artifacts = crate::cache::artifact::ArtifactCache::open(dir.join("artifacts"))
            .expect("open artifact cache");
        let enriched = crate::cache::enriched::EnrichedCache::disabled();
        let build = |source: &str, cache: &crate::cache::artifact::ArtifactCache| {
            fs::write(dir.join("api.kio"), source).expect("write source module");
            let mut diagnostics = String::new();
            let workspace =
                check::compile_workspace_at_buffered(&dir, false, false, &mut diagnostics)
                    .unwrap_or_else(|code| panic!("typecheck failed with {code:?}: {diagnostics}"));
            let root = workspace.root_package.as_ref().expect("typed root");
            let build = root
                .package_file()
                .and_then(|file| file.package_file().build.as_ref())
                .expect("Swift build settings");
            let target = &build.targets[0];
            let prime = kio_prime::emit_module(root.module("api").expect("typed API"));
            let label = build_timing::package_label(root.package());
            let routed = SharedRoutedPackage::new(root, &enriched, &label);
            expect_backend_build(
                "Swift",
                swift_backend(&dir, target, &workspace, &routed, cache),
            );
            let (_, package, _, _) = swift_artifacts(&dir);
            (prime, package)
        };

        let shadowed =
            "mod api; pub fn last[Item](first: Item)[Item](second: Item) -> Item { second }";
        let cold = crate::cache::artifact::ArtifactCache::disabled();
        let (prime, direct) = build(shadowed, &cold);
        assert!(
            direct.contains("func last<Item, ItemN2>(_ first: Item, _ second: ItemN2) -> ItemN2")
        );
        let (reparsed, through_prime) = build(&prime, &cold);
        assert_eq!(reparsed, prime);
        assert_eq!(through_prime, direct);
        assert_eq!(build(shadowed, &artifacts).1, direct);

        let ordinary = "mod api; pub fn last[Item](first: Item)[Payload](second: Payload) -> Payload { second }";
        let (ordinary_prime, renamed) = build(ordinary, &artifacts);
        assert_ne!(ordinary_prime, prime);
        assert!(
            renamed
                .contains("func last<Item, Payload>(_ first: Item, _ second: Payload) -> Payload")
        );
        assert_eq!(build(shadowed, &artifacts).1, direct);
        let _ = fs::remove_dir_all(&dir);
    }
}
