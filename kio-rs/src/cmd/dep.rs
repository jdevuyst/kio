//! Dependency commands for `kio dep` and `kio clean dep`.
//!
//! `kio dep` is a subcommand container for managing the current
//! package's declared dependencies (`<local>.dep.kio` files).
//!
//! - `kio dep fetch [--dry-run] [<name>...]` — resolve dependencies,
//!   honor existing Git locks, and reconcile the materialized modules with
//!   the selected source. A preview validates the same dependency tree,
//!   listing project changes without applying them. Source resolution can
//!   populate the per-user Git cache in either mode.
//! - `kio dep remap [--dry-run] [--prune] [<name>...]` — rebuild selected
//!   modules from saved originals without contacting their providers.
//! - `kio dep update [--allow-breaking] [<name>...]` — re-pin **and**
//!   re-materialize: for each git dependency, re-resolve its `ref` to the
//!   commit it designates **now** and rewrite the `<local>.lock.kio`
//!   (commit + fresh contract digest), **ignoring** the lock's old commit.
//!   Before rewriting an A → B move it runs the contract-compatibility
//!   honesty gate: the dependency's contract surface at the old commit is
//!   compared against the new commit's, and a breaking change to a
//!   **sealed** dependency contract is a dependency error that leaves the
//!   lock unchanged (unless `--allow-breaking` downgrades it to a warning
//!   and proceeds); a breaking change to an **unsealed** contract is a
//!   warning. It then re-materializes every selected dependency's tree
//!   from its current source; a `path` dependency, having no lock, is
//!   re-materialized from its on-disk modules. With no name, every
//!   dependency is updated; with names, only the named ones. The command
//!   reports each git dependency's `old → new` commit move (or that it was
//!   unchanged).
//! - `kio clean dep [--dry-run] [<name>...]` — remove both the
//!   original and remapped module trees.
//!
//! `init --starter-deps` uses the same fetch plan in a staged package.
//! `kio build` / `kio check` / `kio test` consume the re-rooted trees
//! as ordinary source, so the analysis pipeline stays
//! dependency-agnostic. They run from a package
//! root (the directory holding the `<local>.dep.kio` files); a directory
//! that declares no dependency is a 0-exit no-op with a note.

use super::compilation_warnings::WarningPolicy;
use crate::codes::ProblemCode;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::exit_code::ExitCode;
use crate::git_dep::GitAcquisition;
use crate::package_collection::dependency_ownership::{Operation, Ownership};
use crate::package_collection::{
    self, DependencyMaterialization, MaterializeOutcome, PreparedFetch,
};
use crate::path_display::{DisplayPath, report_path};

const HELP_DEP_TEMPLATE: &str = "Usage: kio dep <subcommand>

Manage the current package's declared dependencies (`<local>.dep.kio`).

Subcommands:
  fetch [--dry-run]   Materialize dependencies at their existing Git locks
        [<name>...]    or resolve and lock an unlocked Git dependency.
                      With names, select only those dependencies.
  remap [--dry-run]   Apply current rules to saved originals, offline.
        [--prune]     Permit removal of modules without originals.
        [<name>...]    Omit names to remap every dependency.
  update [<name>...]  Re-pin git dependencies (re-resolve each `ref` to
                      the commit it points at now, rewrite the
                      `<local>.lock.kio`) and re-materialize every
                      dependency, path included. Reports each `old -> new`
                      commit. Runs the contract-compatibility honesty
                      gate; a breaking change to a sealed dependency
                      contract is an error unless `--allow-breaking` is
                      given. With names, only the named dependencies.

Use `kio clean dep --dry-run` to preview removal of materialized dependencies.

Options:
  --dry-run          (fetch, remap) Preview changes without writing project files.
                     Fetch can still populate the Git cache.
  --prune            (remap) Skip confirmation when removing unmatched modules.
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  --allow-breaking   (update) downgrade a sealed-contract break to a
                     warning and proceed, instead of erroring.
  -h, --help         Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 1 for an
internal error, 2 for invalid usage, 11 for a parse error, 12 for an
import error, 13 for a name resolution error and 30 for a dependency
error, including an unknown dependency, a stale lock or a blocked
breaking change. Commands that find everything up to date return 0.

See {base}/specs/cli.md#kio-dep-subcommand for full command behavior.";

const HELP_FETCH_TEMPLATE: &str = "Usage: kio dep fetch [--dry-run] [<name>...]

Materialize the current package's dependencies without building.

Fetch uses an existing Git lock's exact commit, or resolves and locks an
unlocked Git dependency. It restores missing or edited materialized
modules and removes stale ones. Identical files are left untouched.
The report distinguishes Git source acquisition from local changes.

With one or more <name> arguments, only the named dependencies (by
their `<local>.dep.kio` stem) are materialized. An unknown name is a
dependency error. Must be run from a package root.

Options:
  --dry-run     Validate and list changed and removed modules and any
                first lock without writing project files. Dependency
                resolution can still warm the private Git cache.
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  -h, --help    Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 1 for an
internal error, 2 for invalid usage, 11 for a parse error, 12 for an
import error, 13 for a name resolution error and 30 for a dependency
error, including an unknown dependency, a stale lock or a failed fetch.
A successful preview returns 0 even if files would change.

See {base}/specs/cli.md#kio-dep-fetch---dry-run-name for full command behavior.";

const HELP_REMAP_TEMPLATE: &str = "Usage: kio dep remap [--dry-run] [--prune] [<name>...]

Reapply the current dependency rules to the sources in `deps/orig/`.
Write the result to `deps/remapped/`. Omit names to remap all declared
dependencies. Originals and locks stay unchanged. This command never
fetches from Git or reads the upstream directory.

If a remapped module has no saved original, Kio stops before making
changes and lists the affected files. Restore the originals or confirm
removal in a terminal. Use --dry-run --prune to preview the changes.
Use --prune to allow removal without prompting.

Options:
  --prune            Allow removal of every listed module without a prompt.
  --dry-run          Show planned writes and removals without changing files.
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  -h, --help         Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 1 for an
internal error, 2 for invalid usage, 11 for a parse error, 12 for an
import error, 13 for a name resolution error and 30 for a dependency
error, including an unconfirmed removal. A preview succeeds even when
the same command without --dry-run would need confirmation.

See {base}/specs/cli.md#kio-dep-remap---dry-run---prune-name for full command behavior.";

const HELP_UPDATE_TEMPLATE: &str = "Usage: kio dep update [--allow-breaking] [<name>...]

Re-pin the current package's git dependencies.

For each git dependency, re-resolves its `ref` to the commit it points
at now and rewrites the `<local>.lock.kio`, ignoring the commit the
lockfile pinned before. Use this to advance a floating ref (a branch or
tag) to its current commit. It then re-materializes every dependency's
tree from its current source; a `path` dependency, which has no lock, is
re-materialized from its on-disk modules.

Before re-pinning an A -> B move, the dependency's contract surface at
the old commit is compared against the new commit's. A breaking change
(a dropped / narrowed export, or an added host requirement) to a
*sealed* dependency contract is a dependency error and the lock is left
unchanged, unless `--allow-breaking` downgrades it to a warning and
proceeds. A breaking change to an *unsealed* contract is a warning, and
the re-pin proceeds. A compatible move re-pins silently.

With no name, every git dependency is re-pinned; with one or more
<name> arguments, only the named dependencies (by their
`<local>.dep.kio` stem). An unknown name is a dependency error. Each
dependency's resulting `old -> new` commit move (or `unchanged`) is
reported. Must be run from a package root.

Options:
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  --allow-breaking   Downgrade a sealed-contract break to a warning and
                     proceed with the re-pin, instead of erroring.
  -h, --help         Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 1 for an
internal error, 2 for invalid usage, 11 for a parse error, 12 for an
import error, 13 for a name resolution error and 30 for a dependency
error, including an unknown dependency, a failed fetch or a blocked
breaking change.

See {base}/specs/cli.md#kio-dep-update---allow-breaking-name for full command behavior.";

const HELP_CLEAN_TEMPLATE: &str = "Usage: kio clean dep [--dry-run] [<name>...]

Remove the selected dependencies from both `deps/orig/` and `deps/remapped/`.
Omit the names to remove all of them. This can delete edits to tracked files.
The declarations, lock files and shared downloads stay in place.
Run `kio dep fetch` to restore the modules from their sources.

Options:
  --dry-run                 Show what would be removed without changing files.
  --ignore-warning KEYWORD  Hide this warning kind. Repeat to hide others.
  -h, --help                Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 1 for an
internal error, 2 for invalid usage, 11 for a parse error, 12 for an
import error and 30 for a dependency error, including a source conflict.

See {base}/specs/cli.md#kio-clean-dep for full command behavior.";

/// Dispatch for `kio dep <subcommand>`. The container alone is a usage
/// error — same shape as `kio cache` / `kio doc` with no subcommand.
pub fn run(args: &[String]) -> ExitCode {
    run_in_mode(args, cfg!(not(feature = "surface")))
}

pub(crate) fn run_in_mode(args: &[String], prime_only: bool) -> ExitCode {
    if let Some(first) = args.first() {
        match first.as_str() {
            "-h" | "--help" => {
                print_help(prime_only, HELP_DEP_TEMPLATE);
                return ExitCode::Success;
            }
            "fetch" | "remap" => return run_fetch(prime_only, &args[1..], first == "remap"),
            "update" => return run_update(prime_only, &args[1..]),
            other => {
                eprintln!("error: unknown subcommand: kio dep {other}");
                eprintln!();
                print_help_err(prime_only, HELP_DEP_TEMPLATE);
                return ExitCode::Usage;
            }
        }
    }
    eprintln!("error: `kio dep` requires a subcommand");
    eprintln!();
    print_help_err(prime_only, HELP_DEP_TEMPLATE);
    ExitCode::Usage
}

enum FetchSource {
    Provider,
    Originals { prune: bool },
}

fn run_fetch(prime_only: bool, args: &[String], remap: bool) -> ExitCode {
    let (policy, mut args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let (source, help) = if remap {
        let prune = args.iter().any(|arg| arg == "--prune");
        args.retain(|arg| arg != "--prune");
        (FetchSource::Originals { prune }, HELP_REMAP_TEMPLATE)
    } else {
        (FetchSource::Provider, HELP_FETCH_TEMPLATE)
    };
    let (names, dry_run) = match parse_tree_args(prime_only, &args, help) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return ExitCode::Success, // --help
        Err(code) => return code,
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };
    fetch_with_policy(&cwd, &names, dry_run, &policy, source)
}

/// `kio dep update [--allow-breaking] [<name>...]`.
fn run_update(prime_only: bool, args: &[String]) -> ExitCode {
    let (policy, args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let (names, allow_breaking) = match parse_update_args(prime_only, &args) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => return ExitCode::Success, // --help
        Err(code) => return code,
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };
    update_with_policy(&cwd, &names, allow_breaking, &policy)
}

/// Fetch the selected dependencies or preview the project files they need.
pub fn fetch_at(root: &Path, names: &[String], dry_run: bool) -> ExitCode {
    fetch_with_policy(
        root,
        names,
        dry_run,
        &WarningPolicy::default(),
        FetchSource::Provider,
    )
}

fn fetch_with_policy(
    root: &Path,
    names: &[String],
    dry_run: bool,
    policy: &WarningPolicy,
    source: FetchSource,
) -> ExitCode {
    let remap = matches!(source, FetchSource::Originals { .. });
    let filter = (!names.is_empty()).then(|| names.iter().cloned().collect());
    let mut fetch = match PreparedFetch::new(root, filter.as_ref()) {
        Ok(fetch) => fetch,
        Err(diag) => return report_dep_error(&diag),
    };
    if names.is_empty() && fetch.declared_names().next().is_none() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }
    if let Err(code) = select(fetch.declared_names(), names) {
        return code;
    }

    report_selection(
        &fetch.partial_selection_warnings(if remap { "remap" } else { "fetch" }),
        policy,
    );
    let result = match source {
        FetchSource::Provider => super::progress::during(
            if dry_run {
                "Checking dependencies"
            } else {
                "Fetching dependencies"
            },
            || fetch.apply(dry_run),
        ),
        FetchSource::Originals { prune } => {
            let plan = match fetch.plan_remap(dry_run) {
                Ok(plan) => plan,
                Err(diag) => return report_dep_error(&diag),
            };
            if !prune && plan.removals().next().is_some() {
                if let Some(code) = confirm_removals(root, &plan, dry_run) {
                    return code;
                }
                // Re-read the declarations and protected paths after waiting.
                // Never apply an answer to a different list of files.
                fetch = match PreparedFetch::new(root, filter.as_ref()) {
                    Ok(current) => current,
                    Err(diag) => return report_dep_error(&diag),
                };
                match fetch.plan_remap(false) {
                    Ok(current) if current == plan => {}
                    Ok(_) => {
                        eprintln!(
                            "error[dependency-error]: saved modules changed while waiting. No files changed. Run the command again."
                        );
                        return ExitCode::Dep;
                    }
                    Err(diag) => return report_dep_error(&diag),
                }
            }
            super::progress::during(
                if dry_run {
                    "Checking dependencies"
                } else {
                    "Remapping dependencies"
                },
                || fetch.remap(dry_run, &plan),
            )
        }
    };
    let result = match result {
        Ok(result) => result,
        Err(diag) => return report_dep_error(&diag),
    };
    report_selection(&result.selection_warnings, policy);
    report_ownership(&result.ownership, policy);
    for (name, report) in result.dependencies {
        print!(
            "{}",
            crate::diagnostic::style_inline_code(
                &format_fetch_report(&name, dry_run, &report, remap),
                crate::diagnostic::ColorMode::for_stdout()
            )
        );
    }
    ExitCode::Success
}

fn confirm_removals(
    root: &Path,
    plan: &package_collection::RemapPlan,
    dry_run: bool,
) -> Option<ExitCode> {
    let terminal = !dry_run && super::prompt::interactive();
    let mut message = String::from("These remapped modules have no saved original:\n");
    for path in plan.removals() {
        writeln!(
            message,
            "  {}",
            report_path(path.strip_prefix(root).unwrap_or(path))
        )
        .unwrap();
    }
    message.push_str("Restore the missing originals to keep these modules.");
    if dry_run {
        println!(
            "{message}\nRemapping would stop here. Use --dry-run --prune to preview all changes including removals."
        );
        return Some(ExitCode::Success);
    }
    if !terminal {
        eprintln!(
            "error[dependency-error]: {message}\nNo files changed. Use --dry-run --prune to preview removals or --prune to allow them."
        );
        return Some(ExitCode::Dep);
    }
    eprintln!("{message}");
    match super::prompt::confirm("Remove these files and continue remapping?", false) {
        Ok(Some(true)) => None,
        Ok(Some(false) | None) => {
            eprintln!("Remapping cancelled. No files changed.");
            Some(ExitCode::Dep)
        }
        Err(error) => {
            eprintln!("error: cannot read confirmation: {error}. No files changed.");
            Some(ExitCode::Internal)
        }
    }
}

fn format_fetch_report(
    name: &str,
    dry_run: bool,
    report: &DependencyMaterialization,
    remap: bool,
) -> String {
    let kind = if report.git.is_some() { "git" } else { "path" };
    let mut output = match (dry_run, report.outcome) {
        (_, MaterializeOutcome::UpToDate) if remap && report.source_modules == 0 => {
            format!("`{name}`: no saved modules to remap")
        }
        (_, MaterializeOutcome::UpToDate) if remap => format!("`{name}`: up to date"),
        (true, _) if remap => format!("`{name}`: would remap"),
        (false, _) if remap => format!("remapped `{name}`"),
        (false, MaterializeOutcome::Fetched) => format!("fetched `{name}` ({kind})"),
        (true, MaterializeOutcome::Fetched) => format!("`{name}` ({kind}): would materialize"),
        (_, MaterializeOutcome::UpToDate) => {
            if dry_run
                && report
                    .git
                    .as_ref()
                    .is_some_and(|git| git.lock_path.is_some())
            {
                format!("`{name}` ({kind}): would create lock")
            } else {
                format!("`{name}` ({kind}): up to date")
            }
        }
    };
    if let Some(git) = &report.git {
        let commit = short(&git.commit);
        let source = match git.acquisition {
            GitAcquisition::CachedCheckout => format!("cached commit {commit}"),
            GitAcquisition::CachedMirror => format!("cached mirror for {commit}"),
            GitAcquisition::CheckedOrigin => format!("checked origin for {commit}"),
            GitAcquisition::MirrorAfterOriginFailure => {
                format!("resolved {commit} from mirror after origin check failed")
            }
        };
        write!(output, " ({source})").unwrap();
    }
    output.push('\n');
    if dry_run {
        for path in &report.writes {
            writeln!(output, "  write {}", report_path(path)).unwrap();
        }
        for path in &report.removals {
            writeln!(output, "  remove {}", report_path(path)).unwrap();
        }
        if let Some(git) = &report.git
            && let Some(path) = &git.lock_path
        {
            writeln!(output, "  lock {} at {}", report_path(path), git.commit).unwrap();
        }
    }
    output
}

/// Parse the positional names and the optional preview flag.
fn parse_tree_args(
    prime_only: bool,
    args: &[String],
    help: &str,
) -> Result<Option<(Vec<String>, bool)>, ExitCode> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help(prime_only, help);
        return Ok(None);
    }
    let mut names = Vec::new();
    let mut dry_run = false;
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            _ if arg.starts_with('-') => {
                eprintln!("error: unknown flag: {arg}");
                eprintln!();
                print_help_err(prime_only, help);
                return Err(ExitCode::Usage);
            }
            _ => names.push(arg.clone()),
        }
    }
    Ok(Some((names, dry_run)))
}

/// Re-pin the git dependencies of the package rooted at `root`. When
/// `names` is empty every git dependency is re-pinned; otherwise only the
/// named ones. `allow_breaking` downgrades a sealed-contract break from a
/// blocking error to a warning (the `--allow-breaking` flag). Pulled out
/// so tests can drive the command against a temp package without changing
/// the process `cwd`.
pub fn update_at(root: &Path, names: &[String], allow_breaking: bool) -> ExitCode {
    update_with_policy(root, names, allow_breaking, &WarningPolicy::default())
}

fn update_with_policy(
    root: &Path,
    names: &[String],
    allow_breaking: bool,
    policy: &WarningPolicy,
) -> ExitCode {
    let filter = (!names.is_empty()).then(|| names.iter().cloned().collect());
    let prepared = match PreparedFetch::for_update(root, filter.as_ref()) {
        Ok(prepared) => prepared,
        Err(diag) => return report_dep_error(&diag),
    };
    if names.is_empty() && prepared.declared_names().next().is_none() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }

    let selected = match select(prepared.declared_names(), names) {
        Ok(set) => set,
        Err(code) => return code,
    };

    let ownership = match prepared.check_ownership(Operation::Update) {
        Ok(ownership) => ownership,
        Err(diag) => return report_dep_error(&diag),
    };
    report_selection(&prepared.partial_selection_warnings("update"), policy);
    let declared = prepared.into_declarations();

    // Re-pin atomically. Each git dependency's `ref` is re-resolved and run
    // through the honesty gate, and its new lock is *staged* — computed but
    // not written. The whole batch is committed only after every selected
    // dependency has passed its gate, so a blocked sealed break (which
    // returns early here) leaves no lock advanced and therefore no committed
    // tree stale against an advanced lock. Without this, a
    // lock written the moment its own gate passed could outrun a later
    // dependency's block, leaving the consumer in a partial, inconsistent
    // state (exit 30 with some locks moved but their trees un-rematerialized).
    let mut updates: Vec<(&str, crate::git_dep::LockUpdate)> = Vec::new();
    for d in &declared {
        if !names.is_empty() && !selected.contains(&d.dependency.name) {
            continue;
        }
        if let crate::ast::SourceOrigin::Git(source) = &d.dependency.source.origin {
            let update = match super::progress::during("Updating Git dependency", || {
                crate::git_dep::update_git_lock(
                    root,
                    &d.dep_file_path,
                    &d.dependency.name,
                    source,
                    allow_breaking,
                )
            }) {
                Ok(u) => u,
                // A blocked break (or any re-pin error) aborts before any
                // lock is written: every dependency stays on its old commit
                // with its committed tree intact.
                Err(diag) => return report_dep_error(&diag),
            };
            updates.push((&d.dependency.name, update));
        }
    }

    // Every gate passed: commit the staged locks, then materialize. A write
    // failure here is rare (an I/O error), but it too precedes the
    // materialization, so the trees still reflect a consistent set of locks.
    for (_name, update) in &updates {
        if let Err(diag) = update.staged_lock.commit() {
            return report_dep_error(&diag);
        }
    }

    // Materialize every selected dependency's tree so it reflects the
    // current source — for `git`, the commit just re-pinned above; for
    // `path`, its current on-disk modules. `update` re-pins to "now", so it
    // forces a re-materialization (bypassing the up-to-date skip): the
    // re-rooted trees are committed (a consumer ships its dependency's
    // materialized closure), and `update` rewrites them in place to the
    // current source.
    let result = match super::progress::during("Updating dependencies", || {
        PreparedFetch::for_update(root, filter.as_ref())?.update()
    }) {
        Ok(result) => result,
        Err(diag) => return report_dep_error(&diag),
    };
    report_selection(&result.selection_warnings, policy);

    // Report only after the locks and trees are both committed, so the
    // printed outcome matches disk.
    report_ownership(&ownership, policy);
    for (name, update) in &updates {
        report_update(name, update, policy);
    }
    for d in &declared {
        if !names.is_empty() && !selected.contains(&d.dependency.name) {
            continue;
        }
        if matches!(
            d.dependency.source.origin,
            crate::ast::SourceOrigin::Path { .. }
        ) {
            println!("`{}` (path): materialized", d.dependency.name);
        }
    }
    ExitCode::Success
}

/// `kio clean dep [--dry-run] [<name>...]`.
pub(super) fn run_clean(prime_only: bool, args: &[String]) -> ExitCode {
    let (policy, args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let (names, dry_run) = match parse_tree_args(prime_only, &args, HELP_CLEAN_TEMPLATE) {
        Ok(Some(names)) => names,
        Ok(None) => return ExitCode::Success, // --help
        Err(code) => return code,
    };
    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };
    clean_with_policy(&cwd, &names, dry_run, &policy)
}

/// Remove the materialized `<local>/` module tree of each selected
/// dependency from the working directory. The `<local>.dep.kio` declaration
/// and any `<local>.lock.kio` pin are left in place. The tree is the
/// committed materialized closure, so removing it dirties the working tree;
/// `kio dep fetch` (or `git restore`) regenerates it. Pulled out so tests
/// can drive it against a temp package without changing the process `cwd`.
pub fn clean_at(root: &Path, names: &[String]) -> ExitCode {
    clean_with_policy(root, names, false, &WarningPolicy::default())
}

fn clean_with_policy(
    root: &Path,
    names: &[String],
    dry_run: bool,
    policy: &WarningPolicy,
) -> ExitCode {
    let filter = (!names.is_empty()).then(|| names.iter().cloned().collect());
    let prepared = match PreparedFetch::new(root, filter.as_ref()) {
        Ok(prepared) => prepared,
        Err(diag) => return report_dep_error(&diag),
    };
    if prepared.declared_names().next().is_none() && names.is_empty() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }

    let selected = match select(prepared.declared_names(), names) {
        Ok(set) => set,
        Err(code) => return code,
    };

    let ownership = match prepared.check_ownership(Operation::Clean { dry_run }) {
        Ok(ownership) => ownership,
        Err(diag) => return report_dep_error(&diag),
    };
    let declared = prepared.into_declarations();
    report_ownership(&ownership, policy);
    // Inspect every entry before deleting any. A terminal link belongs
    // to the package, but the directory it points to does not.
    let mut plan = Vec::new();
    for d in &declared {
        if !selected.contains(&d.dependency.name) {
            continue;
        }
        for base in [crate::file_kind::ORIGINALS, crate::file_kind::REMAPPED] {
            let dir = root.join(base).join(&d.dependency.name);
            match std::fs::symlink_metadata(&dir) {
                Ok(meta) if meta.is_dir() || meta.is_symlink() => plan.push(dir),
                Ok(_) => {
                    eprintln!(
                        "error: expected a materialized directory at `{}`",
                        DisplayPath(&dir)
                    );
                    return ExitCode::Dep;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    println!("`{}`: nothing to clean", DisplayPath(&dir));
                }
                Err(error) => {
                    eprintln!("error: cannot inspect `{}`: {error}", DisplayPath(&dir));
                    return ExitCode::Internal;
                }
            }
        }
    }
    for dir in plan {
        if dry_run {
            println!("would remove `{}`", DisplayPath(&dir));
            continue;
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => println!("cleaned `{}`", DisplayPath(&dir)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                println!("`{}`: nothing to clean", DisplayPath(&dir));
            }
            Err(e) => {
                eprintln!(
                    "error: cannot remove materialized directory `{}`: {e}",
                    dir.display()
                );
                return ExitCode::Internal;
            }
        }
    }
    ExitCode::Success
}

fn report_selection(messages: &[String], policy: &WarningPolicy) {
    let mut warnings = String::new();
    for warning in messages {
        policy.write(
            &mut warnings,
            ProblemCode::PartialDependencySelection,
            format_args!("{warning}"),
        );
    }
    eprint!("{warnings}");
}

fn report_ownership(ownership: &Ownership, policy: &WarningPolicy) {
    let mut warnings = String::new();
    for warning in &ownership.portability {
        policy.write(
            &mut warnings,
            ProblemCode::NonportableOutputPath,
            format_args!("{warning}"),
        );
    }
    eprint!("{warnings}");
    for pending in &ownership.notices {
        println!("{pending}");
    }
}

/// Print the `old -> new` (or `unchanged`) line for one re-pinned git
/// dependency, abbreviating commits to the first 12 hex chars (enough to
/// identify a commit, the convention `git log --oneline` uses). When the
/// re-pin adopted a breaking contract change — an unsealed break, or a
/// sealed break overridden by `--allow-breaking` — a warning naming the
/// breaking changes is printed to stderr first.
fn report_update(name: &str, update: &crate::git_dep::LockUpdate, policy: &WarningPolicy) {
    if let Some(gate) = &update.gate
        && gate.breaking
        && policy.visible(ProblemCode::BreakingDependencyUpdate)
    {
        let qualifier = if gate.sealed {
            "sealed contract (adopted with --allow-breaking)"
        } else {
            "unsealed contract"
        };
        eprintln!(
            "warning[{}]: `{name}` (git): re-pin adopts a breaking change to its {qualifier}:",
            ProblemCode::BreakingDependencyUpdate.keyword()
        );
        for reason in &gate.reasons {
            eprintln!("  - {reason}");
        }
    }
    if update.is_unchanged() {
        println!("`{name}` (git): unchanged ({})", short(&update.new_commit));
    } else {
        match &update.old_commit {
            Some(old) => println!(
                "`{name}` (git): {} -> {}",
                short(old),
                short(&update.new_commit)
            ),
            None => println!(
                "`{name}` (git): pinned {} (first lock)",
                short(&update.new_commit)
            ),
        }
    }
}

/// The 12-char abbreviation of a 40-char commit SHA for display. A
/// non-SHA-shaped string (shouldn't happen — the resolver validates) is
/// shown verbatim so the output never silently truncates something
/// unexpected.
fn short(commit: &str) -> &str {
    if commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        &commit[..12]
    } else {
        commit
    }
}

/// Resolve the user-named dependency set against the declared ones. An
/// empty `names` selects everything (the caller distinguishes "all" from
/// "named" by `names.is_empty()`), so the returned set is the full set in
/// that case. A named dependency that matches no declaration is a
/// dependency error naming the unknown name and the available ones.
fn select<'a>(
    declared: impl IntoIterator<Item = &'a str>,
    names: &[String],
) -> Result<BTreeSet<String>, ExitCode> {
    let available: BTreeSet<&str> = declared.into_iter().collect();
    if names.is_empty() {
        return Ok(available.into_iter().map(str::to_owned).collect());
    }
    let mut selected = BTreeSet::new();
    for name in names {
        if !available.contains(name.as_str()) {
            eprintln!(
                "error: no dependency named `{name}` in this package; declared: {}",
                available
                    .iter()
                    .map(|n| format!("`{n}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            return Err(ExitCode::Dep);
        }
        selected.insert(name.clone());
    }
    Ok(selected)
}

/// Parse `kio dep update`'s arguments: the positional `<name>...` plus the
/// `--allow-breaking` flag (which downgrades a sealed-contract break from a
/// blocking error to a warning). Handles `-h` / `--help` (returning
/// `Ok(None)`) and rejects any other unknown flag. Returns `Ok(Some((names,
/// allow_breaking)))` on success.
fn parse_update_args(
    prime_only: bool,
    args: &[String],
) -> Result<Option<(Vec<String>, bool)>, ExitCode> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help(prime_only, HELP_UPDATE_TEMPLATE);
        return Ok(None);
    }
    let mut names = Vec::new();
    let mut allow_breaking = false;
    for arg in args {
        match arg.as_str() {
            "--allow-breaking" => allow_breaking = true,
            _ if arg.starts_with('-') => {
                eprintln!("error: unknown flag: {arg}");
                eprintln!();
                print_help_err(prime_only, HELP_UPDATE_TEMPLATE);
                return Err(ExitCode::Usage);
            }
            _ => names.push(arg.clone()),
        }
    }
    Ok(Some((names, allow_breaking)))
}

/// Render a dependency-resolution diagnostic to stderr and return its
/// exit code, the same path the implicit materialization step uses.
fn report_dep_error(diag: &crate::pass::resolve::LocatedError) -> ExitCode {
    let source = std::fs::read_to_string(&diag.file_path).unwrap_or_default();
    crate::cmd::check::eprint_error(&diag.file_path, &source, &diag.error);
    diag.error.exit_code()
}

fn print_help(prime_only: bool, template: &str) {
    crate::help::print(template, prime_only);
}

fn print_help_err(prime_only: bool, template: &str) {
    eprintln!(
        "{}",
        crate::help::render(
            template,
            prime_only,
            crate::diagnostic::ColorMode::for_stderr()
        )
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn dep_with_no_subcommand_exits_usage() {
        assert_eq!(run(&[]), ExitCode::Usage);
    }

    #[test]
    fn dep_with_unknown_subcommand_exits_usage() {
        assert_eq!(run(&argv(&["bogus"])), ExitCode::Usage);
    }

    #[test]
    fn dep_help_succeeds() {
        assert_eq!(run(&argv(&["-h"])), ExitCode::Success);
        assert_eq!(run(&argv(&["--help"])), ExitCode::Success);
    }

    #[test]
    fn fetch_and_update_help_succeed() {
        assert_eq!(run(&argv(&["fetch", "--help"])), ExitCode::Success);
        assert_eq!(run(&argv(&["fetch", "-h"])), ExitCode::Success);
        assert_eq!(run(&argv(&["update", "--help"])), ExitCode::Success);
        assert_eq!(run(&argv(&["update", "-h"])), ExitCode::Success);
    }

    /// An unknown flag on `fetch` / `update` is a usage error, caught
    /// before any filesystem read (so it needs no package on disk).
    #[test]
    fn unknown_flag_exits_usage() {
        assert_eq!(
            run_fetch(false, &argv(&["--bogus"]), false),
            ExitCode::Usage
        );
        assert_eq!(
            run_fetch(false, &argv(&["--force"]), false),
            ExitCode::Usage
        );
        assert_eq!(run_update(false, &argv(&["--bogus"])), ExitCode::Usage);
    }

    /// A package with no `*.dep.kio` files: fetch / update both exit 0
    /// with the no-dependencies note, touching nothing.
    #[test]
    fn no_dependencies_is_noop_success() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert_eq!(update_at(dir.path(), &[], false), ExitCode::Success);
    }

    /// A named dependency that matches no declaration is a dependency
    /// error (exit 30) for both fetch and update.
    #[test]
    fn unknown_named_dependency_is_dep_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        // Declare a local `path` dependency so the dep set is non-empty.
        std::fs::create_dir_all(dir.path().join("lib")).expect("mk lib");
        std::fs::write(dir.path().join("lib/lib.pkg.kio"), "pkg lib;\n").expect("write lib");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;\n\nsource {\n  path \"lib/lib.pkg.kio\";\n}\n",
        )
        .expect("write dep");
        assert_eq!(
            fetch_at(dir.path(), &["nope".to_owned()], false),
            ExitCode::Dep
        );
        assert_eq!(
            update_at(dir.path(), &["nope".to_owned()], false),
            ExitCode::Dep
        );
        assert_eq!(clean_at(dir.path(), &["nope".to_owned()]), ExitCode::Dep);
    }

    /// `update` materializes a `path` dependency (re-rooting its modules
    /// under the consumer tree) and, having no lock, writes no lockfile.
    #[test]
    fn update_path_dependency_materializes() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.path().join("vendor/greet/src")).expect("mk dep dir");
        std::fs::write(
            dir.path().join("vendor/greet/greet.pkg.kio"),
            "pkg greet;\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/greet/src/hello.kio"),
            "mod hello;\n",
        )
        .expect("write dep mod");
        std::fs::write(
            dir.path().join("greet.dep.kio"),
            "dep greet;\n\nsource {\n  path \"vendor/greet/greet.pkg.kio\";\n}\n",
        )
        .expect("write dep");
        assert_eq!(update_at(dir.path(), &[], false), ExitCode::Success);
        // The path dependency's module is re-rooted under its local name.
        assert!(dir.path().join("deps/remapped/greet/hello.kio").exists());
        // A path dependency carries no lockfile.
        assert!(!dir.path().join("greet.lock.kio").exists());
    }

    /// `clean` removes a materialized `path` dependency's re-rooted tree
    /// while leaving the declaration in place; re-running `fetch` restores
    /// it, and a second `clean` is a success no-op.
    #[test]
    fn clean_removes_materialized_tree() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.path().join("vendor/greet/src")).expect("mk dep dir");
        std::fs::write(
            dir.path().join("vendor/greet/greet.pkg.kio"),
            "pkg greet;\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/greet/src/hello.kio"),
            "mod hello;\n",
        )
        .expect("write dep mod");
        std::fs::write(
            dir.path().join("greet.dep.kio"),
            "dep greet;\n\nsource {\n  path \"vendor/greet/greet.pkg.kio\";\n}\n",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert!(dir.path().join("deps/remapped/greet/hello.kio").exists());

        // clean removes the materialized tree but leaves the declaration.
        assert_eq!(clean_at(dir.path(), &[]), ExitCode::Success);
        assert!(!dir.path().join("deps/remapped/greet").exists());
        assert!(dir.path().join("greet.dep.kio").exists());

        // A second clean has nothing to remove and still succeeds.
        assert_eq!(clean_at(dir.path(), &[]), ExitCode::Success);

        // fetch re-materializes the removed tree.
        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert!(dir.path().join("deps/remapped/greet/hello.kio").exists());
    }

    /// `rehost` rebinds a re-rooted module's host items to a provider with
    /// a **local** rewrite: each `host type` becomes a transparent alias to
    /// the provider's type and each `host fn` a forwarding wrapper. Because
    /// the rewritten items stay exported, a module that imports them across
    /// modules keeps its import unchanged — no importer redirect.
    #[test]
    fn fetch_rehost_rebinds_locally() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::write(
            dir.path().join("src/provtypes.kio"),
            "mod provtypes;\n\nhost type Str role(str);\n",
        )
        .expect("write type provider");
        std::fs::write(
            dir.path().join("src/provfn.kio"),
            "mod provfn;\n\nimport provtypes {type Str}\n\nhost fn shout(s: Str);\n",
        )
        .expect("write function provider");
        std::fs::create_dir_all(dir.path().join("vendor/lib/src")).expect("mk dep");
        std::fs::write(
            dir.path().join("vendor/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  greet;\n  types;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/lib/src/types.kio"),
            "mod types;\n\nhost type Str role(str);\n",
        )
        .expect("write types");
        std::fs::write(
            dir.path().join("vendor/lib/src/greet.kio"),
            "mod greet;

import types {type Str}

host fn shout(p0: Str) -> .;

pub fn greet(s: Str) -> . { shout(s) }
",
        )
        .expect("write greet");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"vendor/lib/lib.pkg.kio\";
}

rehost lib/greet to provfn;
rehost lib/types to provtypes;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);

        // The host type is rebound as a transparent alias to the provider.
        let types = std::fs::read_to_string(dir.path().join("deps/remapped/lib/types.kio"))
            .expect("read types");
        assert!(
            types.contains("import provtypes as _rehost_hahcgphghehjhagfhd;"),
            "types: {types}"
        );
        assert!(
            types.contains("pub type Str = _rehost_hahcgphghehjhagfhd.Str;"),
            "types: {types}"
        );

        let greet = std::fs::read_to_string(dir.path().join("deps/remapped/lib/greet.kio"))
            .expect("read greet");
        // The host fn is rebound as a forwarding wrapper to its provider.
        assert!(
            greet.contains("import provfn as _rehost_hahcgphggggo;"),
            "greet: {greet}"
        );
        assert!(
            greet.contains("pub fn shout(p0: Str) { _rehost_hahcgphggggo.shout(p0) }"),
            "greet: {greet}"
        );
        // The cross-module `import types { type Str }` stays put — the alias is
        // re-exported from `lib/types`, so no importer redirect is needed.
        assert!(
            greet.contains("import lib/types { type Str }"),
            "greet: {greet}"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn fetch_rehost_avoids_recursive_member_provider_alias() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  provider;\n}\n",
        )
        .expect("write pkg");
        std::fs::write(
            dir.path().join("src/provider.kio"),
            "mod provider;\n\nhost fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
        )
        .expect("write provider");
        std::fs::create_dir_all(dir.path().join("vendor/lib/src")).expect("mk dep");
        std::fs::write(
            dir.path().join("vendor/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  api;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/lib/src/api.kio"),
            "mod api;

host fn loop[S][R](step: S -> (S | R), state: S) -> R;

rec(loop) fn _rehost_hahcgphggjgegfhc(_value: .) -> . { () }
",
        )
        .expect("write api");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"vendor/lib/lib.pkg.kio\";
}

rehost lib/api to provider;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let api = std::fs::read_to_string(dir.path().join("deps/remapped/lib/api.kio"))
            .expect("read api");
        assert!(
            api.contains("import provider as _rehost_hahcgphggjgegfhc_n2;"),
            "api: {api}"
        );
        assert!(
            api.contains("_rehost_hahcgphggjgegfhc_n2.loop[S][R]("),
            "api: {api}"
        );
        crate::cmd::check::analyze_workspace_at(dir.path(), false)
            .expect("rehosted package with fresh provider alias analyzes");
    }

    /// `retype` drops a re-rooted module's matched `newtype`s, imports the
    /// same names from the consumer's counterpart, and redirects *other*
    /// modules' imports of those newtypes — the `newtype` analogue of
    /// `rehost`. A congruent counterpart must exist on the consumer side.
    #[test]
    fn fetch_retype_remaps_and_redirects() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  local;\n}\n",
        )
        .expect("write pkg");
        // The consumer holds the congruent counterpart newtype.
        std::fs::write(
            dir.path().join("src/local.kio"),
            "mod local;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write local");
        std::fs::create_dir_all(dir.path().join("vendor/lib/src")).expect("mk dep");
        std::fs::write(
            dir.path().join("vendor/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n  relay;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/lib/src/store.kio"),
            "mod store;

pub type { Tag: . { pub mk; pub get; }; };

pub fn make_tag() -> Tag { Tag.mk(()) }
",
        )
        .expect("write store");
        std::fs::write(
            dir.path().join("vendor/lib/src/relay.kio"),
            "mod relay;

import store {type Tag; fn make_tag}

pub fn relay_tag() -> Tag { make_tag() }
",
        )
        .expect("write relay");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"vendor/lib/lib.pkg.kio\";
}

retype lib/store to local;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let store = std::fs::read_to_string(dir.path().join("deps/remapped/lib/store.kio"))
            .expect("read store");
        // The original-slot alias preserves both the public type and its members.
        assert!(
            store.contains("import local as _rehost_gmgpgdgbgm;"),
            "store: {store}"
        );
        assert!(
            !store.contains("import local { type Tag }"),
            "store: {store}"
        );
        assert!(
            store.contains("pub type Tag = _rehost_gmgpgdgbgm.Tag;"),
            "store: {store}"
        );
        assert!(
            !crate::pass::parser::parse(&store)
                .expect("materialized source parses")
                .items
                .iter()
                .any(|item| matches!(item, crate::ast::Item::Newtype(nominal) if nominal.name == "Tag")),
            "store still declares Tag: {store}"
        );
        let relay = std::fs::read_to_string(dir.path().join("deps/remapped/lib/relay.kio"))
            .expect("read relay");
        // `relay`'s `import lib/store { type Tag }` is redirected to the
        // counterpart; `make_tag` (a non-retyped fn) keeps its `from`.
        assert!(
            relay.contains("import local { type Tag }"),
            "relay: {relay}"
        );
        assert!(
            relay.contains("import lib/store { fn make_tag }"),
            "relay: {relay}"
        );
    }

    #[cfg(feature = "surface")]
    #[test]
    fn fetch_retype_avoids_function_and_literal_provider_aliases() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  core/store;\n}\n",
        )
        .expect("write pkg");
        std::fs::create_dir_all(dir.path().join("src/core")).expect("mk core");
        std::fs::write(
            dir.path().join("src/core/store.kio"),
            "mod core/store;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write counterpart");
        std::fs::create_dir_all(dir.path().join("vendor/lib/src")).expect("mk dep");
        std::fs::write(
            dir.path().join("vendor/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/lib/src/store.kio"),
            "mod store;

pub type { Tag: . { pub mk; pub get; }; };

fn _rehost_gdgphcgfcphdhegphcgf() -> . { () }

lit _rehost_gdgphcgfcphdhegphcgf_n2 = 2;
",
        )
        .expect("write store");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"vendor/lib/lib.pkg.kio\";
}

retype lib/store to core/store;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let store = std::fs::read_to_string(dir.path().join("deps/remapped/lib/store.kio"))
            .expect("read store");
        assert!(
            store.contains("import core/store as _rehost_gdgphcgfcphdhegphcgf_n3;"),
            "store: {store}"
        );
        assert!(
            store.contains("pub type Tag = _rehost_gdgphcgfcphdhegphcgf_n3.Tag;"),
            "store: {store}"
        );
        crate::cmd::check::analyze_workspace_at(dir.path(), false)
            .expect("retyped package with fresh provider alias analyzes");
    }

    /// A `retype` whose `to` module has no same-named, congruent
    /// counterpart is a dependency error at materialization, not a
    /// downstream typecheck failure.
    #[test]
    fn fetch_retype_incongruent_counterpart_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  local;\n}\n",
        )
        .expect("write pkg");
        // Counterpart `Tag` has an incongruent payload (`!` vs the dep's `.`).
        std::fs::write(
            dir.path().join("src/local.kio"),
            "mod local;\n\npub type { Tag: ! { pub mk; pub get; }; };\n",
        )
        .expect("write local");
        std::fs::create_dir_all(dir.path().join("vendor/lib/src")).expect("mk dep");
        std::fs::write(
            dir.path().join("vendor/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("vendor/lib/src/store.kio"),
            "mod store;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write store");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"vendor/lib/lib.pkg.kio\";
}

retype lib/store to local;
",
        )
        .expect("write dep");

        assert_ne!(fetch_at(dir.path(), &[], false), ExitCode::Success);
    }

    #[test]
    fn short_abbreviates_sha_and_passes_through_other() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(short(sha), "0123456789ab");
        assert_eq!(short("main"), "main");
    }

    /// Assemble a consumer package at `dir` with a single local `path`
    /// dependency `greetlib` (one module `greet.kio`), the natural shape a
    /// user would write: the dependency package lives in a `vendor/`
    /// subtree, separate from the `greetlib/` directory its modules
    /// materialize into. The dependency is unmaterialized until the first
    /// fetch.
    fn write_path_dependency_consumer(dir: &Path) {
        std::fs::create_dir(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("deps/remapped")).unwrap();
        std::fs::write(dir.join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.join("vendor/greetlib/src")).expect("mk vendor");
        std::fs::write(
            dir.join("vendor/greetlib/greetlib.pkg.kio"),
            "pkg greetlib;\n",
        )
        .expect("write dep pkg");
        std::fs::write(dir.join("vendor/greetlib/src/greet.kio"), "mod greet;\n")
            .expect("write dep mod");
        std::fs::write(
            dir.join("greetlib.dep.kio"),
            "dep greetlib;\n\nsource {\n  path \"vendor/greetlib/greetlib.pkg.kio\";\n}\n",
        )
        .expect("write dep");
    }

    fn fetch_once(dir: &Path) -> MaterializeOutcome {
        let outcomes = PreparedFetch::new(dir, None)
            .expect("prepare fetch")
            .materialize(false)
            .expect("materialize");
        outcomes["greetlib"].outcome
    }

    /// The first fetch materializes the dependency (`Fetched`); a second
    /// fetch with nothing changed is the skip-if-already-materialized no-op
    /// (`UpToDate`). This is the redundant-fetch case the skip exists to
    /// elide.
    #[test]
    fn fetch_when_already_materialized_is_up_to_date() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_path_dependency_consumer(dir.path());

        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::Fetched,
            "first fetch materializes"
        );
        // The re-rooted module is on disk under the `greetlib/` prefix.
        assert!(dir.path().join("deps/remapped/greetlib/greet.kio").exists());

        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::UpToDate,
            "second fetch with nothing changed is a no-op"
        );
    }

    /// When the materialized tree drifts from the source — here a stale
    /// extra module left behind, and a hand-deleted current module — the
    /// next fetch is no longer a no-op: it re-materializes (`Fetched`),
    /// pruning the stale file and rewriting the missing one. The skip must
    /// not mask a partial / drifted tree.
    #[test]
    fn fetch_when_stale_refetches() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_path_dependency_consumer(dir.path());
        assert_eq!(fetch_once(dir.path()), MaterializeOutcome::Fetched);

        // A stale module the source no longer has must trigger a re-fetch
        // (the full path prunes it).
        std::fs::write(
            dir.path().join("deps/remapped/greetlib/stale.kio"),
            "mod greetlib/stale;\n",
        )
        .expect("write stale");
        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::Fetched,
            "an extra stale module is not up to date"
        );
        assert!(
            !dir.path().join("deps/remapped/greetlib/stale.kio").exists(),
            "the stale module was pruned by the re-fetch"
        );
        // Now current again.
        assert_eq!(fetch_once(dir.path()), MaterializeOutcome::UpToDate);

        // A hand-deleted current module must also trigger a re-fetch.
        std::fs::remove_file(dir.path().join("deps/remapped/greetlib/greet.kio"))
            .expect("rm greet");
        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::Fetched,
            "a missing module is not up to date"
        );
        assert!(
            dir.path().join("deps/remapped/greetlib/greet.kio").exists(),
            "rewritten"
        );
    }

    #[test]
    fn clean_accepts_incomplete_edits_in_selected_outputs() {
        for names in [argv(&["greetlib"]), vec![]] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            fetch_once(root);
            let module = root.join("deps/remapped/greetlib/greet.kio");
            let edited = b"this is an incomplete module header\n";
            std::fs::write(&module, edited).unwrap();

            assert_eq!(update_at(root, &names, false), ExitCode::Parse);
            assert_eq!(
                clean_with_policy(root, &names, true, &WarningPolicy::default()),
                ExitCode::Success
            );
            assert_eq!(std::fs::read(&module).unwrap(), edited);
            assert_eq!(clean_at(root, &names), ExitCode::Success);
            assert!(!root.join("deps/remapped/greetlib").exists());
            assert!(root.join("greetlib.dep.kio").is_file());
            assert!(root.join("vendor/greetlib/src/greet.kio").is_file());
        }
    }

    #[test]
    fn clean_still_checks_declarations_sources_and_unselected_outputs() {
        for invalid in [
            "greetlib.dep.kio",
            "src/main.kio",
            "deps/remapped/other/greet.kio",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            fetch_once(root);
            let module = root.join("deps/remapped/greetlib/greet.kio");
            let original = std::fs::read(&module).unwrap();
            std::fs::write(
                root.join("other.dep.kio"),
                r#"dep other; source { path "vendor/greetlib/greetlib.pkg.kio"; }"#,
            )
            .unwrap();
            std::fs::create_dir(root.join("deps/remapped/other")).unwrap();
            std::fs::write(root.join(invalid), "incomplete input\n").unwrap();

            for dry_run in [true, false] {
                assert_eq!(
                    clean_with_policy(
                        root,
                        &argv(&["greetlib"]),
                        dry_run,
                        &WarningPolicy::default()
                    ),
                    ExitCode::Parse,
                    "{invalid}",
                );
                assert_eq!(std::fs::read(&module).unwrap(), original);
                assert!(root.join(invalid).is_file());
            }
        }
    }

    #[test]
    fn materialization_requires_the_declared_spelling_but_clean_can_remove_an_alias() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        let listed = root.join("deps/remapped/GREETLIB");
        std::fs::create_dir(&listed).unwrap();
        let edited = listed.join("greet.kio");
        std::fs::write(&edited, "incomplete input\n").unwrap();
        let selected = root.join("deps/remapped/greetlib");
        let same = selected.is_dir();
        if !same {
            std::fs::create_dir(&selected).unwrap();
        }
        let names = argv(&["greetlib"]);
        // On a case-sensitive volume the other directory is not
        // a declared dependency, so neither command owns its contents.
        assert_eq!(
            fetch_at(root, &names, true),
            if same {
                ExitCode::Dep
            } else {
                ExitCode::Success
            }
        );
        assert_eq!(
            clean_with_policy(root, &names, true, &WarningPolicy::default()),
            ExitCode::Success
        );
        assert!(edited.is_file());
        assert_eq!(clean_at(root, &names), ExitCode::Success);
        assert_eq!(edited.is_file(), !same);
        assert!(!selected.is_dir());
    }

    #[test]
    fn materialization_does_not_publish_under_a_misspelled_module_path() {
        use std::fs;

        for (listed, wanted) in [
            ("GREETLIB", "greetlib"),
            ("greetlib/MODEL", "greetlib/model"),
            ("greetlib/model/GREET.kio", "greetlib/model/greet.kio"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            let source = root.join("vendor/greetlib/src");
            fs::create_dir(source.join("model")).unwrap();
            fs::write(source.join("model/greet.kio"), "mod model/greet;").unwrap();

            let existing = root.join("deps/remapped").join(listed);
            if listed.ends_with(".kio") {
                fs::create_dir_all(existing.parent().unwrap()).unwrap();
                fs::write(&existing, "mod greetlib/model/greet;").unwrap();
            } else {
                fs::create_dir_all(&existing).unwrap();
            }
            if root.join("deps/remapped").join(wanted).exists() {
                // The native lookup works but a fresh walk would see the
                // wrong spelling and either prune or reject the module.
                assert_eq!(fetch_at(root, &[], true), ExitCode::Dep, "{listed}");
                assert_eq!(fetch_at(root, &[], false), ExitCode::Dep, "{listed}");
                assert_eq!(update_at(root, &[], false), ExitCode::Dep, "{listed}");
                assert!(existing.exists());
                assert!(!root.join("deps/remapped/greetlib/greet.kio").exists());
            } else {
                assert_eq!(fetch_at(root, &[], false), ExitCode::Success, "{listed}");
                assert!(
                    root.join("deps/remapped/greetlib/model/greet.kio")
                        .is_file()
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dependency_commands_protect_consumer_inputs_in_the_selected_tree() {
        use std::{fs, os::unix::fs::symlink};

        for name in [
            "app.pkg.kio",
            "greetlib.dep.kio",
            "remote.lock.kio",
            "REMOTE.LOCK.KIO",
            "src/main.kio",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            if name == "src/main.kio" {
                fs::write(root.join(name), "mod main;\n").unwrap();
            } else if name.eq_ignore_ascii_case("remote.lock.kio") {
                fs::write(
                    root.join("remote.dep.kio"),
                    r#"dep remote; source { git "unused"; ref "main"; }"#,
                )
                .unwrap();
                fs::write(root.join(name), r#"lock remote; resolved { git "unused"; ref "main"; commit "revision"; sig "digest"; }"#).unwrap();
            }
            let original = fs::read(root.join(name)).unwrap();
            fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
            fs::rename(
                root.join(name),
                root.join("deps/remapped/greetlib/text.lock.kio"),
            )
            .unwrap();
            symlink(
                root.join("deps/remapped/greetlib/text.lock.kio"),
                root.join(name),
            )
            .unwrap();
            let name = if name == "REMOTE.LOCK.KIO" {
                if !root.join("remote.lock.kio").is_symlink() {
                    continue;
                }
                "remote.lock.kio"
            } else {
                name
            };

            let names = argv(&["greetlib"]);
            let selected = BTreeSet::from(["greetlib".to_owned()]);
            for force in [false, true] {
                let error = package_collection::materialize_dependencies_filtered(
                    root,
                    Some(&selected),
                    force,
                )
                .expect_err(name);
                assert!(error.error.diag().1.contains(name));
            }
            for dry_run in [true, false] {
                assert_eq!(fetch_at(root, &names, dry_run), ExitCode::Dep, "{name}");
                assert_eq!(
                    clean_with_policy(root, &names, dry_run, &WarningPolicy::default()),
                    ExitCode::Dep,
                    "{name}"
                );
            }
            assert_eq!(update_at(root, &names, false), ExitCode::Dep, "{name}");
            assert_eq!(fs::read(root.join(name)).unwrap(), original);
            assert!(!root.join("deps/remapped/greetlib/greet.kio").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn dependency_commands_check_all_outputs_before_changing_the_first() {
        use std::{fs, os::unix::fs::symlink};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        fs::write(
            root.join("a.dep.kio"),
            r#"dep a; source { path "vendor/greetlib/greetlib.pkg.kio"; }"#,
        )
        .unwrap();
        fs::create_dir(root.join("deps/remapped/a")).unwrap();
        fs::write(root.join("deps/remapped/a/edited.kio"), "mod a/edited;\n").unwrap();
        fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
        fs::write(root.join("text"), "mod main;\n").unwrap();
        symlink("../../../text", root.join("deps/remapped/greetlib/step")).unwrap();
        symlink("deps/remapped/greetlib/step", root.join("alias")).unwrap();
        symlink("../alias", root.join("src/main.kio")).unwrap();

        let error = package_collection::materialize_dependencies(root).unwrap_err();
        assert!(error.error.diag().1.contains("src/main.kio"));
        assert_eq!(fetch_at(root, &[], false), ExitCode::Dep);
        assert_eq!(update_at(root, &[], false), ExitCode::Dep);
        assert_eq!(clean_at(root, &[]), ExitCode::Dep);
        assert_eq!(
            fs::read_to_string(root.join("src/main.kio")).unwrap(),
            "mod main;\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("deps/remapped/a/edited.kio")).unwrap(),
            "mod a/edited;\n"
        );
        assert!(!root.join("deps/remapped/a/greet.kio").exists());
    }

    #[cfg(unix)]
    #[test]
    fn materializing_through_a_directory_link_must_preserve_authored_modules() {
        use std::{fs, os::unix::fs::symlink};

        for nested in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            fs::create_dir(root.join("src/independent")).unwrap();
            let input = root.join("src/independent/local.kio");
            fs::write(&input, "mod independent/local;\n").unwrap();
            if nested {
                fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
                symlink(
                    "../../../src/independent",
                    root.join("deps/remapped/greetlib/inside"),
                )
                .unwrap();
            } else {
                symlink("../../src/independent", root.join("deps/remapped/greetlib")).unwrap();
            }
            // An unused link is a leaf. Only the required directory blocks publication.
            let expected = if nested {
                ExitCode::Success
            } else {
                ExitCode::Dep
            };
            assert_eq!(fetch_at(root, &[], true), expected);
            assert_eq!(fetch_at(root, &[], false), expected);
            assert_eq!(update_at(root, &[], false), expected);
            assert_eq!(
                fs::read_to_string(&input).unwrap(),
                "mod independent/local;\n"
            );
            assert_eq!(
                clean_with_policy(root, &[], true, &WarningPolicy::default()),
                ExitCode::Success
            );
            assert_eq!(clean_at(root, &[]), ExitCode::Success);
            assert!(!root.join("deps/remapped/greetlib").exists());
            assert_eq!(
                fs::read_to_string(input).unwrap(),
                "mod independent/local;\n"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn cleaning_a_distinct_terminal_link_preserves_the_consumer_link() {
        use std::{fs, os::unix::fs::symlink};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        fs::create_dir(root.join("store")).unwrap();
        fs::write(root.join("store/text"), "mod main;\n").unwrap();
        symlink("../../store", root.join("deps/remapped/greetlib")).unwrap();
        symlink("store", root.join("alias")).unwrap();
        symlink("../alias/text", root.join("src/main.kio")).unwrap();

        assert_eq!(clean_at(root, &[]), ExitCode::Success);
        assert!(!root.join("deps/remapped/greetlib").is_symlink());
        assert_eq!(
            fs::read_to_string(root.join("src/main.kio")).unwrap(),
            "mod main;\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn fetch_and_clean_can_replace_a_looping_generated_link() {
        use std::{fs, os::unix::fs::symlink};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        fetch_once(root);
        let module = root.join("deps/remapped/greetlib/greet.kio");
        let bytes = fs::read(&module).unwrap();
        let selected = argv(&["greetlib"]);

        for clean in [false, true] {
            fs::remove_file(&module).unwrap();
            symlink("greet.kio", &module).unwrap();
            if clean {
                assert_eq!(clean_at(root, &selected), ExitCode::Success);
                assert!(!module.is_symlink());
                assert!(!root.join("deps/remapped/greetlib").exists());
            } else {
                assert_eq!(fetch_at(root, &selected, true), ExitCode::Success);
                assert!(module.is_symlink());
                assert_eq!(fetch_at(root, &selected, false), ExitCode::Success);
                assert_eq!(fs::read(&module).unwrap(), bytes);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_selected_link_does_not_hide_an_independent_directory_from_parsing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        std::fs::create_dir(root.join("src/independent")).unwrap();
        let edited = root.join("src/independent/local.kio");
        std::fs::write(&edited, "incomplete input\n").unwrap();
        let selected = root.join("deps/remapped/greetlib");
        std::os::unix::fs::symlink("../../src/independent", &selected).unwrap();

        assert_eq!(fetch_at(root, &[], true), ExitCode::Parse);
        assert_eq!(clean_at(root, &[]), ExitCode::Parse);
        assert!(selected.is_symlink());
        assert!(edited.is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_current_module_must_remain_readable_after_pruning() {
        use std::{fs, os::unix::fs::symlink};

        for update in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            assert_eq!(fetch_once(root), MaterializeOutcome::Fetched);
            let out = root.join("deps/remapped/greetlib");
            let module = out.join("greet.kio");
            let expected = fs::read(&module).unwrap();
            fs::rename(&module, out.join("content")).unwrap();
            fs::create_dir(out.join("old")).unwrap();
            fs::create_dir(out.join("unrelated")).unwrap();
            let stale = out.join("old/unused.kio");
            fs::write(&stale, "mod greetlib/old/unused;").unwrap();
            symlink("old/../content", &module).unwrap();

            assert_eq!(fs::read(&module).unwrap(), expected);
            assert_eq!(fetch_at(root, &[], true), ExitCode::Success);
            let preview = PreparedFetch::new(root, None)
                .unwrap()
                .materialize(true)
                .unwrap();
            assert_eq!(
                preview["greetlib"].writes,
                [Path::new("deps/remapped/greetlib/greet.kio")]
            );
            assert!(module.is_symlink() && stale.exists());
            let code = if update {
                update_at(root, &[], false)
            } else {
                fetch_at(root, &[], false)
            };
            assert_eq!(code, ExitCode::Success);
            assert!(!stale.exists());
            assert!(!module.is_symlink());
            assert!(!out.join("old").exists());
            assert!(out.join("unrelated").is_dir());
            assert_eq!(fs::read(out.join("content")).unwrap(), expected);
            assert_eq!(fs::read(&module).unwrap(), expected);
            assert_eq!(fetch_once(root), MaterializeOutcome::UpToDate);
        }
    }

    #[cfg(unix)]
    #[test]
    fn spelling_errors_point_at_the_module_entry_not_its_referent() {
        use std::{fs, os::unix::fs::symlink};

        for dangling in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            let out = root.join("deps/remapped/greetlib");
            fs::create_dir(&out).unwrap();
            if !dangling {
                fs::write(out.join("backing-file"), "unrelated").unwrap();
            }
            symlink("backing-file", out.join("GREET.kio")).unwrap();
            if !out.join("greet.kio").is_symlink() {
                continue;
            }
            let error = PreparedFetch::new(root, None)
                .unwrap()
                .materialize(true)
                .err()
                .unwrap();
            let message = error.error.diag().1;
            assert!(message.contains("greet.kio"), "{message}");
            assert!(message.contains("spelling"), "{message}");
            assert!(!message.contains("backing-file"), "{message}");
        }
    }

    #[test]
    fn a_consumer_cannot_be_its_own_source_but_can_clean_its_copy() {
        use std::fs;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        fs::write(root.join("src/app.kio"), "mod app;").unwrap();
        fs::write(
            root.join("greetlib.dep.kio"),
            "dep greetlib; source { path \"app.pkg.kio\"; }",
        )
        .unwrap();
        for dry_run in [true, false] {
            let error = PreparedFetch::new(root, None)
                .unwrap()
                .materialize(dry_run)
                .err()
                .unwrap();
            assert!(error.error.diag().1.contains("itself"));
            assert!(!root.join("deps/remapped/greetlib").exists());
        }
        assert_eq!(update_at(root, &[], false), ExitCode::Dep);
        assert!(!root.join("deps/remapped/greetlib").exists());
        fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
        fs::write(
            root.join("deps/remapped/greetlib/app.kio"),
            "mod greetlib/app;",
        )
        .unwrap();
        assert_eq!(clean_at(root, &[]), ExitCode::Success);
        assert!(!root.join("deps/remapped/greetlib").exists());
        assert_eq!(
            fs::read_to_string(root.join("src/app.kio")).unwrap(),
            "mod app;"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_required_directory_link_is_never_writable_and_others_are_leaves() {
        use std::{fs, os::unix::fs::symlink};

        for required in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            let vendor = root.join("vendor/greetlib/src");
            let copy = root.join("deps/remapped/greetlib");
            let neighbor = dir.path().join("other");
            fs::create_dir(&neighbor).unwrap();
            fs::write(neighbor.join("other.pkg.kio"), "pkg other;").unwrap();
            fs::write(neighbor.join("keep.kio"), "mod keep;").unwrap();
            fs::create_dir(&copy).unwrap();
            symlink("../../../other", copy.join("nested")).unwrap();
            if required {
                fs::create_dir(vendor.join("nested")).unwrap();
                fs::write(vendor.join("nested/item.kio"), "mod nested/item;").unwrap();
            }
            let expected = if required {
                ExitCode::Dep
            } else {
                ExitCode::Success
            };
            assert_eq!(fetch_at(root, &[], true), expected);
            assert!(!copy.join("greet.kio").exists());
            assert_eq!(fetch_at(root, &[], false), expected);
            assert_eq!(update_at(root, &[], false), expected);
            assert_eq!(copy.join("greet.kio").is_file(), !required);
            assert!(copy.join("nested").is_symlink());
            assert!(!neighbor.join("item.kio").exists());
            assert_eq!(
                fs::read_to_string(neighbor.join("keep.kio")).unwrap(),
                "mod keep;"
            );
            assert_eq!(
                fs::read_to_string(neighbor.join("other.pkg.kio")).unwrap(),
                "pkg other;"
            );
        }
    }

    #[test]
    fn fetch_preview_lists_drift_and_leaves_every_file_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);

        let preview = PreparedFetch::new(root, None)
            .unwrap()
            .materialize(true)
            .unwrap();
        assert_eq!(
            format_fetch_report("greetlib", true, &preview["greetlib"], false),
            "`greetlib` (path): would materialize\n  write deps/orig/greetlib/greet.kio\n  write deps/remapped/greetlib/greet.kio\n",
        );
        assert!(!root.join("deps/remapped/greetlib").exists());

        assert_eq!(fetch_once(root), MaterializeOutcome::Fetched);
        let module = root.join("deps/remapped/greetlib/greet.kio");
        let obsolete = root.join("deps/remapped/greetlib/obsolete.kio");
        let edited = b"this is an incomplete module header\n";
        let stale = b"this stale file also fails to parse\n";
        std::fs::write(&module, edited).unwrap();
        std::fs::write(&obsolete, stale).unwrap();
        let preview = PreparedFetch::new(root, None)
            .unwrap()
            .materialize(true)
            .unwrap();
        assert_eq!(
            format_fetch_report("greetlib", true, &preview["greetlib"], false),
            "`greetlib` (path): would materialize\n  write deps/remapped/greetlib/greet.kio\n  remove deps/remapped/greetlib/obsolete.kio\n",
        );
        assert_eq!(std::fs::read(&module).unwrap(), edited);
        assert_eq!(std::fs::read(&obsolete).unwrap(), stale);

        assert_eq!(fetch_once(root), MaterializeOutcome::Fetched);
        assert_ne!(std::fs::read(&module).unwrap(), edited);
        assert!(!obsolete.exists());
        let preview = PreparedFetch::new(root, None)
            .unwrap()
            .materialize(true)
            .unwrap();
        assert_eq!(
            format_fetch_report("greetlib", true, &preview["greetlib"], false),
            "`greetlib` (path): up to date\n",
        );
    }

    #[test]
    fn fetch_preview_rejects_an_incompatible_output_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source = root.join("vendor/greetlib/src/nested");
        let blocked = root.join("deps/remapped/greetlib/nested");
        let target = blocked.join("item.kio");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
        std::fs::write(source.join("item.kio"), "mod nested/item;").unwrap();
        std::fs::write(&blocked, "obstructing regular file").unwrap();
        for dry_run in [true, false] {
            let error = PreparedFetch::new(root, None)
                .unwrap()
                .materialize(dry_run)
                .err()
                .unwrap();
            assert!(error.file_path.ends_with("greetlib/nested/item.kio"));
            assert!(
                error
                    .error
                    .diag()
                    .1
                    .contains("cannot write materialized module")
            );
            assert!(!root.join("deps/remapped/greetlib/greet.kio").exists());
        }

        std::fs::remove_file(&blocked).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        let error = PreparedFetch::new(root, None)
            .unwrap()
            .materialize(true)
            .err()
            .unwrap();
        assert!(error.error.diag().1.contains("expected a regular file"));
        assert!(target.is_dir());
        assert!(!root.join("deps/remapped/greetlib/greet.kio").exists());
    }

    #[test]
    fn dependency_commands_preserve_unselected_declared_path_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source_root = root.join("deps/remapped/greetlib/vendor");
        std::fs::create_dir_all(&source_root).unwrap();
        let package = source_root.join("nested.pkg.kio");
        let original = "pkg nested;\n";
        std::fs::write(&package, original).unwrap();
        std::fs::write(source_root.join("item.kio"), "mod item;\n").unwrap();
        std::fs::write(
            root.join("second.dep.kio"),
            "dep second; source { path \"deps/remapped/greetlib/vendor/nested.pkg.kio\"; }",
        )
        .unwrap();
        let selected = vec!["greetlib".to_owned()];
        assert_eq!(fetch_at(root, &selected, true), ExitCode::Dep);
        assert_eq!(fetch_at(root, &selected, false), ExitCode::Dep);
        assert_eq!(update_at(root, &selected, false), ExitCode::Dep);
        assert_eq!(clean_at(root, &selected), ExitCode::Dep);
        assert_eq!(std::fs::read_to_string(package).unwrap(), original);
        assert!(source_root.join("item.kio").is_file());
        assert!(!root.join("deps/remapped/greetlib/greet.kio").exists());
    }

    #[test]
    fn dependency_commands_accept_a_separate_ancestor_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(dir.path().join("source.pkg.kio"), "pkg source;\n").unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/entry.kio"), "mod entry;\n").unwrap();
        std::fs::write(root.join("demo.pkg.kio"), "pkg demo;\n").unwrap();
        std::fs::write(
            root.join("library.dep.kio"),
            "dep library; source { path \"../source.pkg.kio\"; }",
        )
        .unwrap();

        assert_eq!(fetch_at(&root, &[], true), ExitCode::Success);
        assert!(!root.join("deps/remapped/library").exists());
        assert_eq!(fetch_at(&root, &[], false), ExitCode::Success);
        assert!(root.join("deps/remapped/library/entry.kio").is_file());
        assert_eq!(update_at(&root, &[], false), ExitCode::Success);
        assert_eq!(clean_at(&root, &[]), ExitCode::Success);
        assert!(dir.path().join("src/entry.kio").is_file());
    }

    #[test]
    fn fetch_replaces_a_managed_entry_without_truncating_the_linked_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source = root.join("vendor/greetlib/src/greet.kio");
        let target = root.join("deps/remapped/greetlib/greet.kio");
        std::fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
        std::fs::hard_link(&source, &target).unwrap();
        let original = std::fs::read(&source).unwrap();

        assert_eq!(fetch_at(root, &[], true), ExitCode::Success);
        assert_eq!(std::fs::read(&target).unwrap(), original);
        assert_eq!(fetch_at(root, &[], false), ExitCode::Success);
        assert_ne!(std::fs::read(&target).unwrap(), original);
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert_eq!(clean_at(root, &[]), ExitCode::Success);
        assert_eq!(std::fs::read(&source).unwrap(), original);
    }

    #[test]
    fn dependency_ownership_distinguishes_native_case_from_portability() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        std::fs::create_dir(root.join("deps/remapped/GREETLIB")).unwrap();
        std::fs::write(
            root.join("deps/remapped/GREETLIB/nested.pkg.kio"),
            "pkg nested;",
        )
        .unwrap();
        std::fs::write(
            root.join("second.dep.kio"),
            "dep second; source { path \"deps/remapped/GREETLIB/nested.pkg.kio\"; }",
        )
        .unwrap();
        let selection = BTreeSet::from(["greetlib".to_owned()]);
        let prepare = || PreparedFetch::new(root, Some(&selection)).unwrap();
        if root.join("deps/remapped/greetlib").exists() {
            assert!(prepare().check_ownership(Operation::Fetch).is_err());
        } else {
            let ownership = prepare().check_ownership(Operation::Preview).unwrap();
            assert!(
                ownership
                    .portability
                    .iter()
                    .any(|message| message.contains("GREETLIB"))
            );
            assert!(ownership.notices.is_empty());
            assert!(!root.join("deps/remapped/greetlib").exists());
            #[cfg(unix)]
            {
                std::fs::create_dir(root.join("separate")).unwrap();
                std::os::unix::fs::symlink("../../separate", root.join("deps/remapped/greetlib"))
                    .unwrap();
                let ownership = prepare()
                    .check_ownership(Operation::Clean { dry_run: true })
                    .unwrap();
                assert!(ownership.portability.iter().any(|s| s.contains("GREETLIB")));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn direct_materialization_checks_ownership_before_writing() {
        use package_collection::{materialize_dependencies, materialize_dependencies_filtered};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        std::os::unix::fs::symlink("../../vendor/greetlib", root.join("deps/remapped/greetlib"))
            .unwrap();
        let selection = BTreeSet::from(["greetlib".to_owned()]);
        let source = root.join("vendor/greetlib/src/greet.kio");
        for force in [None, Some(false), Some(true)] {
            let result = match force {
                None => materialize_dependencies(root),
                Some(force) => {
                    materialize_dependencies_filtered(root, Some(&selection), force).map(|_| ())
                }
            };
            let error = result.expect_err("the destination is the original source");
            assert!(error.error.diag().1.contains("is a link"));
            assert_eq!(std::fs::read_to_string(&source).unwrap(), "mod greet;\n");
        }
    }

    #[cfg(unix)]
    #[test]
    fn dependency_source_access_includes_intermediate_manifest_links() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        symlink("../../vendor/greetlib", root.join("deps/remapped/greetlib")).unwrap();
        symlink("deps/remapped/greetlib", root.join("alias")).unwrap();
        std::fs::write(
            root.join("greetlib.dep.kio"),
            r#"dep greetlib; source { path "alias/greetlib.pkg.kio"; }"#,
        )
        .unwrap();
        for dry_run in [true, false] {
            assert_eq!(
                clean_with_policy(root, &[], dry_run, &WarningPolicy::default()),
                ExitCode::Dep
            );
            assert!(root.join("alias/greetlib.pkg.kio").is_file());
        }
    }

    #[cfg(unix)]
    #[test]
    fn dependency_source_access_includes_module_links_and_parent_traversals() {
        use std::os::unix::fs::symlink;

        for module_link in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            write_path_dependency_consumer(root);
            std::fs::create_dir(root.join("deps/remapped/greetlib")).unwrap();
            let module = root.join("vendor/greetlib/src/greet.kio");
            if module_link {
                std::fs::rename(&module, root.join("vendor/greetlib/body")).unwrap();
                symlink(
                    "../../../vendor/greetlib/body",
                    root.join("deps/remapped/greetlib/step"),
                )
                .unwrap();
                symlink("../../../deps/remapped/greetlib/step", &module).unwrap();
            } else {
                std::fs::create_dir(root.join("deps/remapped/greetlib/stub")).unwrap();
                symlink(
                    "deps/remapped/greetlib/stub/../../../../vendor/greetlib",
                    root.join("alias"),
                )
                .unwrap();
                std::fs::write(
                    root.join("greetlib.dep.kio"),
                    r#"dep greetlib; source { path "alias/greetlib.pkg.kio"; }"#,
                )
                .unwrap();
            }
            assert_eq!(fetch_at(root, &[], true), ExitCode::Dep);
            assert_eq!(fetch_at(root, &[], false), ExitCode::Dep);
            assert_eq!(update_at(root, &[], false), ExitCode::Dep);
            assert_eq!(clean_at(root, &[]), ExitCode::Dep);
            assert_eq!(std::fs::read_to_string(module).unwrap(), "mod greet;\n");
            if !module_link {
                assert!(root.join("alias/greetlib.pkg.kio").is_file());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn dependency_source_access_must_be_clear_before_unlinking() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write_path_dependency_consumer(root);
        symlink("../../vendor/greetlib", root.join("deps/remapped/greetlib")).unwrap();
        symlink("vendor/greetlib", root.join("alias")).unwrap();
        if !root.join("deps/remapped/GREETLIB").is_symlink() {
            return;
        }
        std::fs::write(
            root.join("greetlib.dep.kio"),
            r#"dep greetlib; source { path "deps/remapped/GREETLIB/greetlib.pkg.kio"; }"#,
        )
        .unwrap();
        for dry_run in [true, false] {
            assert_eq!(
                clean_with_policy(root, &[], dry_run, &WarningPolicy::default()),
                ExitCode::Dep
            );
            assert!(
                root.join("deps/remapped/GREETLIB/greetlib.pkg.kio")
                    .is_file()
            );
        }
        std::fs::write(
            root.join("greetlib.dep.kio"),
            r#"dep greetlib; source { path "ALIAS/greetlib.pkg.kio"; }"#,
        )
        .unwrap();
        assert_eq!(clean_at(root, &[]), ExitCode::Success);
        assert!(!root.join("deps/remapped/greetlib").is_symlink());
        assert!(root.join("ALIAS/greetlib.pkg.kio").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn clean_distinguishes_distinct_links_from_a_declared_source_access_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source_root = root.join("vendor/greetlib");
        let managed = root.join("deps/remapped/greetlib");
        let declaration = root.join("greetlib.dep.kio");
        std::os::unix::fs::symlink(&source_root, &managed).unwrap();
        std::os::unix::fs::symlink(&source_root, root.join("alias")).unwrap();
        std::fs::write(
            &declaration,
            "dep greetlib; source { path \"alias/greetlib.pkg.kio\"; }",
        )
        .unwrap();

        assert_eq!(fetch_at(root, &[], true), ExitCode::Dep);
        assert_eq!(clean_at(root, &[]), ExitCode::Success);
        assert!(!managed.is_symlink());
        assert!(source_root.join("greetlib.pkg.kio").is_file());

        std::os::unix::fs::symlink(&source_root, &managed).unwrap();
        std::fs::write(
            &declaration,
            "dep greetlib; source { path \"deps/remapped/greetlib/greetlib.pkg.kio\"; }",
        )
        .unwrap();
        assert_eq!(clean_at(root, &[]), ExitCode::Dep);
        assert!(managed.is_symlink());
        assert!(source_root.join("greetlib.pkg.kio").is_file());
    }

    #[test]
    fn fetch_report_separates_a_lock_only_preview_from_git_acquisition() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let report = DependencyMaterialization {
            outcome: MaterializeOutcome::UpToDate,
            source_modules: 1,
            writes: Vec::new(),
            removals: Vec::new(),
            git: Some(crate::package_collection::DependencyGitSource {
                acquisition: GitAcquisition::CheckedOrigin,
                commit: commit.to_owned(),
                lock_path: Some("greetlib.lock.kio".into()),
            }),
        };
        assert_eq!(
            format_fetch_report("greetlib", true, &report, false),
            format!(
                "`greetlib` (git): would create lock (checked origin for 0123456789ab)\n  lock greetlib.lock.kio at {commit}\n"
            ),
        );
    }

    #[test]
    fn fetch_at_accepts_preview_and_an_unchanged_second_fetch() {
        let dir = tempfile::tempdir().expect("tempdir");
        write_path_dependency_consumer(dir.path());
        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert_eq!(fetch_at(dir.path(), &[], true), ExitCode::Success);
    }
}
