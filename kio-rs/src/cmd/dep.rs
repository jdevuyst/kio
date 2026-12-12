//! Implementation of `kio dep <subcommand>`.
//!
//! `kio dep` is a subcommand container for managing the current
//! package's declared dependencies (`<local>.dep.kio` files).
//!
//! - `kio dep fetch [--dry-run] [<name>...]` — resolve dependencies,
//!   honor existing Git locks, and reconcile the materialized modules with
//!   the selected source. A preview validates the same dependency tree,
//!   listing project changes without applying them. Source resolution can
//!   populate the per-user Git cache in either mode.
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
//! - `kio dep clean [<name>...]` — remove the materialized module trees.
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
use crate::path_display::DisplayPath;

const HELP_DEP_TEMPLATE: &str = "Usage: kio dep <subcommand>

Manage the current package's declared dependencies (`<local>.dep.kio`).

Subcommands:
  fetch [--dry-run]   Materialize dependencies at their existing Git locks
        [<name>...]    or resolve and lock an unlocked Git dependency.
                      With names, select only those dependencies.
  update [<name>...]  Re-pin git dependencies (re-resolve each `ref` to
                      the commit it points at now, rewrite the
                      `<local>.lock.kio`) and re-materialize every
                      dependency, path included. Reports each `old -> new`
                      commit. Runs the contract-compatibility honesty
                      gate; a breaking change to a sealed dependency
                      contract is an error unless `--allow-breaking` is
                      given. With names, only the named dependencies.
  clean [<name>...]   Remove the materialized dependency trees (the
                      generated `<local>/` modules). The `.dep.kio`
                      declarations and `.lock.kio` pins are left in place.
                      With names, only the named dependencies' trees.

Options:
  --dry-run          (fetch) Preview changed and removed modules and any
                     first lock. The private Git cache can still be warmed.
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  --allow-breaking   (update) downgrade a sealed-contract break to a
                     warning and proceed, instead of erroring.
  -h, --help         Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success / no-op (the
package declares no dependency, or selected dependencies are up to date);
2 on CLI usage error (missing / unknown subcommand, unknown
flag); 30 on dependency error (a fetch / clone / ref-resolution
failure, a stale lockfile, an unknown named dependency, a blocked
sealed-contract break on `update`); 1 on internal error.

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

Exit codes (per {base}/specs/exit-codes.md): 0 on success / no-op; 2 on
CLI usage error (unknown flag); 30 on dependency error (fetch / clone /
ref-resolution failure, stale lockfile, unknown named dependency); 1 on
internal error.

See {base}/specs/cli.md#kio-dep-fetch---dry-run-name for full command behavior.";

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

Exit codes (per {base}/specs/exit-codes.md): 0 on success / no-op; 2 on
CLI usage error (unknown flag); 30 on dependency error (fetch / clone /
ref-resolution failure, unknown named dependency, a blocked
sealed-contract break); 1 on internal error.

See {base}/specs/cli.md#kio-dep-update---allow-breaking-name for full command behavior.";

const HELP_CLEAN_TEMPLATE: &str = "Usage: kio dep clean [<name>...]

Remove the current package's materialized dependency trees.

Deletes the re-rooted `<local>/...` module tree each dependency was
materialized into. The `<local>.dep.kio` declarations and any
`<local>.lock.kio` pins are left untouched. The trees are the committed
materialized closure, so removing them dirties the working tree;
re-materialize with `kio dep fetch` (or restore them with `git`).

With one or more <name> arguments, only the named dependencies' trees
are removed; an unknown name is a dependency error. Must be run from a
package root.

Options:
  --ignore-warning KEYWORD  Hide this warning kind; repeatable.
  -h, --help    Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success / no-op; 2 on
CLI usage error (unknown flag); 30 on dependency error (unknown named
dependency); 1 on internal error (a tree could not be removed).

See {base}/specs/cli.md#kio-dep-clean-name for full command behavior.";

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
            "fetch" => return run_fetch(prime_only, &args[1..]),
            "update" => return run_update(prime_only, &args[1..]),
            "clean" => return run_clean(prime_only, &args[1..]),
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

/// `kio dep fetch [--dry-run] [<name>...]`.
fn run_fetch(prime_only: bool, args: &[String]) -> ExitCode {
    let (policy, args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let (names, dry_run) = match parse_fetch_args(prime_only, &args) {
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
    fetch_with_policy(&cwd, &names, dry_run, &policy)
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
    fetch_with_policy(root, names, dry_run, &WarningPolicy::default())
}

fn fetch_with_policy(
    root: &Path,
    names: &[String],
    dry_run: bool,
    policy: &WarningPolicy,
) -> ExitCode {
    let filter = (!names.is_empty()).then(|| names.iter().cloned().collect());
    let fetch = match PreparedFetch::new(root, filter.as_ref()) {
        Ok(fetch) => fetch,
        Err(diag) => return report_dep_error(&diag),
    };
    if fetch.declared_names().next().is_none() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }
    if let Err(code) = select(fetch.declared_names(), names) {
        return code;
    }

    let result = match super::progress::during(
        if dry_run {
            "Checking dependencies"
        } else {
            "Fetching dependencies"
        },
        || fetch.apply(dry_run),
    ) {
        Ok(result) => result,
        Err(diag) => return report_dep_error(&diag),
    };
    report_ownership(&result.ownership, policy);
    for (name, report) in result.dependencies {
        print!(
            "{}",
            crate::diagnostic::style_inline_code(
                &format_fetch_report(&name, dry_run, &report),
                crate::diagnostic::ColorMode::for_stdout()
            )
        );
    }
    ExitCode::Success
}

fn format_fetch_report(name: &str, dry_run: bool, report: &DependencyMaterialization) -> String {
    let kind = if report.git.is_some() { "git" } else { "path" };
    let mut output = match (dry_run, report.outcome) {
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
            writeln!(output, "  write {}", DisplayPath(path)).unwrap();
        }
        for path in &report.removals {
            writeln!(output, "  remove {}", DisplayPath(path)).unwrap();
        }
        if let Some(git) = &report.git
            && let Some(path) = &git.lock_path
        {
            writeln!(output, "  lock {} at {}", DisplayPath(path), git.commit).unwrap();
        }
    }
    output
}

/// Parse the positional names and the optional preview flag.
fn parse_fetch_args(
    prime_only: bool,
    args: &[String],
) -> Result<Option<(Vec<String>, bool)>, ExitCode> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help(prime_only, HELP_FETCH_TEMPLATE);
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
                print_help_err(prime_only, HELP_FETCH_TEMPLATE);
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
    let declared = match package_collection::read_dependency_files(root) {
        Ok(d) => d,
        Err(diag) => return report_dep_error(&diag),
    };
    if declared.is_empty() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }

    let selected = match select(declared.iter().map(|d| d.dependency.name.as_str()), names) {
        Ok(set) => set,
        Err(code) => return code,
    };

    let filter = (!names.is_empty()).then(|| selected.clone());

    let ownership = match Ownership::check(
        root,
        declared
            .iter()
            .map(|d| (d.dep_file_path.as_path(), &d.dependency)),
        filter.as_ref(),
        Operation::Materialize,
    ) {
        Ok(ownership) => ownership,
        Err(diag) => return report_dep_error(&diag),
    };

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
    if let Err(diag) = super::progress::during("Updating dependencies", || {
        package_collection::materialize_dependencies_filtered(root, filter.as_ref(), true)
    }) {
        return report_dep_error(&diag);
    }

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

/// `kio dep clean [<name>...]`.
fn run_clean(prime_only: bool, args: &[String]) -> ExitCode {
    let (policy, args) = match WarningPolicy::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let names = match parse_names(prime_only, &args, HELP_CLEAN_TEMPLATE) {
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
    clean_with_policy(&cwd, &names, &policy)
}

/// Remove the materialized `<local>/` module tree of each selected
/// dependency from the working directory. The `<local>.dep.kio` declaration
/// and any `<local>.lock.kio` pin are left in place. The tree is the
/// committed materialized closure, so removing it dirties the working tree;
/// `kio dep fetch` (or `git restore`) regenerates it. Pulled out so tests
/// can drive it against a temp package without changing the process `cwd`.
pub fn clean_at(root: &Path, names: &[String]) -> ExitCode {
    clean_with_policy(root, names, &WarningPolicy::default())
}

fn clean_with_policy(root: &Path, names: &[String], policy: &WarningPolicy) -> ExitCode {
    let declared = match package_collection::read_dependency_files(root) {
        Ok(d) => d,
        Err(diag) => return report_dep_error(&diag),
    };
    if declared.is_empty() {
        println!("no dependencies declared");
        return ExitCode::Success;
    }

    let selected = match select(declared.iter().map(|d| d.dependency.name.as_str()), names) {
        Ok(set) => set,
        Err(code) => return code,
    };

    let ownership = match Ownership::check(
        root,
        declared
            .iter()
            .map(|d| (d.dep_file_path.as_path(), &d.dependency)),
        Some(&selected),
        Operation::Clean,
    ) {
        Ok(ownership) => ownership,
        Err(diag) => return report_dep_error(&diag),
    };
    report_ownership(&ownership, policy);
    for d in &declared {
        if !names.is_empty() && !selected.contains(&d.dependency.name) {
            continue;
        }
        let dir = root.join(&d.dependency.name);
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => println!("cleaned `{}`", d.dependency.name),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                println!("`{}`: nothing to clean", d.dependency.name);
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

/// Parse the positional `<name>...` arguments shared by `fetch` /
/// `update`, handling `-h` / `--help` (printing `help` and returning
/// `Ok(None)` for the caller to exit 0) and rejecting unknown flags.
/// Returns `Ok(Some(names))` with the positional dependency names.
fn parse_names(
    prime_only: bool,
    args: &[String],
    help: &str,
) -> Result<Option<Vec<String>>, ExitCode> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help(prime_only, help);
        return Ok(None);
    }
    let mut names = Vec::new();
    for arg in args {
        if arg.starts_with('-') {
            eprintln!("error: unknown flag: {arg}");
            eprintln!();
            print_help_err(prime_only, help);
            return Err(ExitCode::Usage);
        }
        names.push(arg.clone());
    }
    Ok(Some(names))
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
        assert_eq!(run_fetch(false, &argv(&["--bogus"])), ExitCode::Usage);
        assert_eq!(run_fetch(false, &argv(&["--force"])), ExitCode::Usage);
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
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.path().join("src/greet")).expect("mk dep dir");
        std::fs::write(dir.path().join("src/greet/greet.pkg.kio"), "pkg greet;\n")
            .expect("write dep pkg");
        std::fs::write(dir.path().join("src/greet/hello.kio"), "mod hello;\n")
            .expect("write dep mod");
        std::fs::write(
            dir.path().join("greet.dep.kio"),
            "dep greet;\n\nsource {\n  path \"src/greet/greet.pkg.kio\";\n}\n",
        )
        .expect("write dep");
        assert_eq!(update_at(dir.path(), &[], false), ExitCode::Success);
        // The path dependency's module is re-rooted under its local name.
        assert!(dir.path().join("greet/hello.kio").exists());
        // A path dependency carries no lockfile.
        assert!(!dir.path().join("greet.lock.kio").exists());
    }

    /// `clean` removes a materialized `path` dependency's re-rooted tree
    /// while leaving the declaration in place; re-running `fetch` restores
    /// it, and a second `clean` is a success no-op.
    #[test]
    fn clean_removes_materialized_tree() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.path().join("src/greet")).expect("mk dep dir");
        std::fs::write(dir.path().join("src/greet/greet.pkg.kio"), "pkg greet;\n")
            .expect("write dep pkg");
        std::fs::write(dir.path().join("src/greet/hello.kio"), "mod hello;\n")
            .expect("write dep mod");
        std::fs::write(
            dir.path().join("greet.dep.kio"),
            "dep greet;\n\nsource {\n  path \"src/greet/greet.pkg.kio\";\n}\n",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert!(dir.path().join("greet/hello.kio").exists());

        // clean removes the materialized tree but leaves the declaration.
        assert_eq!(clean_at(dir.path(), &[]), ExitCode::Success);
        assert!(!dir.path().join("greet").exists());
        assert!(dir.path().join("greet.dep.kio").exists());

        // A second clean has nothing to remove and still succeeds.
        assert_eq!(clean_at(dir.path(), &[]), ExitCode::Success);

        // fetch re-materializes the removed tree.
        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        assert!(dir.path().join("greet/hello.kio").exists());
    }

    /// `rehost` rebinds a re-rooted module's host items to a provider with
    /// a **local** rewrite: each `host type` becomes a transparent alias to
    /// the provider's type and each `host fn` a forwarding wrapper. Because
    /// the rewritten items stay exported, a module that imports them across
    /// modules keeps its import unchanged — no importer redirect.
    #[test]
    fn fetch_rehost_rebinds_locally() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::write(
            dir.path().join("provtypes.kio"),
            "mod provtypes;\n\nhost type Str role(str);\n",
        )
        .expect("write type provider");
        std::fs::write(
            dir.path().join("provfn.kio"),
            "mod provfn;\n\nimport provtypes {type Str}\n\nhost fn shout(s: Str);\n",
        )
        .expect("write function provider");
        std::fs::create_dir_all(dir.path().join("src/lib")).expect("mk dep");
        std::fs::write(
            dir.path().join("src/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  greet;\n  types;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("src/lib/types.kio"),
            "mod types;\n\nhost type Str role(str);\n",
        )
        .expect("write types");
        std::fs::write(
            dir.path().join("src/lib/greet.kio"),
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
  path \"src/lib/lib.pkg.kio\";
}

rehost lib/greet to provfn;
rehost lib/types to provtypes;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);

        // The host type is rebound as a transparent alias to the provider.
        let types = std::fs::read_to_string(dir.path().join("lib/types.kio")).expect("read types");
        assert!(
            types.contains("import provtypes as _rehost_hahcgphghehjhagfhd;"),
            "types: {types}"
        );
        assert!(
            types.contains("pub type Str = _rehost_hahcgphghehjhagfhd.Str;"),
            "types: {types}"
        );

        let greet = std::fs::read_to_string(dir.path().join("lib/greet.kio")).expect("read greet");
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
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  provider;\n}\n",
        )
        .expect("write pkg");
        std::fs::write(
            dir.path().join("provider.kio"),
            "mod provider;\n\nhost fn loop[S][R](step: S -> (S | R), state: S) -> R;\n",
        )
        .expect("write provider");
        std::fs::create_dir_all(dir.path().join("src/lib")).expect("mk dep");
        std::fs::write(
            dir.path().join("src/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  api;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("src/lib/api.kio"),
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
  path \"src/lib/lib.pkg.kio\";
}

rehost lib/api to provider;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let api = std::fs::read_to_string(dir.path().join("lib/api.kio")).expect("read api");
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
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  local;\n}\n",
        )
        .expect("write pkg");
        // The consumer holds the congruent counterpart newtype.
        std::fs::write(
            dir.path().join("local.kio"),
            "mod local;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write local");
        std::fs::create_dir_all(dir.path().join("src/lib")).expect("mk dep");
        std::fs::write(
            dir.path().join("src/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n  relay;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("src/lib/store.kio"),
            "mod store;

pub type { Tag: . { pub mk; pub get; }; };

pub fn make_tag() -> Tag { Tag.mk(()) }
",
        )
        .expect("write store");
        std::fs::write(
            dir.path().join("src/lib/relay.kio"),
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
  path \"src/lib/lib.pkg.kio\";
}

retype lib/store to local;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let store = std::fs::read_to_string(dir.path().join("lib/store.kio")).expect("read store");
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
        let relay = std::fs::read_to_string(dir.path().join("lib/relay.kio")).expect("read relay");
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
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  core/store;\n}\n",
        )
        .expect("write pkg");
        std::fs::create_dir_all(dir.path().join("core")).expect("mk core");
        std::fs::write(
            dir.path().join("core/store.kio"),
            "mod core/store;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write counterpart");
        std::fs::create_dir_all(dir.path().join("src/lib")).expect("mk dep");
        std::fs::write(
            dir.path().join("src/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("src/lib/store.kio"),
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
  path \"src/lib/lib.pkg.kio\";
}

retype lib/store to core/store;
",
        )
        .expect("write dep");

        assert_eq!(fetch_at(dir.path(), &[], false), ExitCode::Success);
        let store = std::fs::read_to_string(dir.path().join("lib/store.kio")).expect("read store");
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
        std::fs::write(
            dir.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  local;\n}\n",
        )
        .expect("write pkg");
        // Counterpart `Tag` has an incongruent payload (`!` vs the dep's `.`).
        std::fs::write(
            dir.path().join("local.kio"),
            "mod local;\n\npub type { Tag: ! { pub mk; pub get; }; };\n",
        )
        .expect("write local");
        std::fs::create_dir_all(dir.path().join("src/lib")).expect("mk dep");
        std::fs::write(
            dir.path().join("src/lib/lib.pkg.kio"),
            "pkg lib;\n\nbridge {\n  store;\n}\n",
        )
        .expect("write dep pkg");
        std::fs::write(
            dir.path().join("src/lib/store.kio"),
            "mod store;\n\npub type { Tag: . { pub mk; pub get; }; };\n",
        )
        .expect("write store");
        std::fs::write(
            dir.path().join("lib.dep.kio"),
            "dep lib;

source {
  path \"src/lib/lib.pkg.kio\";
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
        std::fs::write(dir.join("app.pkg.kio"), "pkg app;\n").expect("write pkg");
        std::fs::create_dir_all(dir.join("vendor/greetlib")).expect("mk vendor");
        std::fs::write(
            dir.join("vendor/greetlib/greetlib.pkg.kio"),
            "pkg greetlib;\n",
        )
        .expect("write dep pkg");
        std::fs::write(dir.join("vendor/greetlib/greet.kio"), "mod greet;\n")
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
        assert!(dir.path().join("greetlib/greet.kio").exists());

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
            dir.path().join("greetlib/stale.kio"),
            "mod greetlib/stale;\n",
        )
        .expect("write stale");
        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::Fetched,
            "an extra stale module is not up to date"
        );
        assert!(
            !dir.path().join("greetlib/stale.kio").exists(),
            "the stale module was pruned by the re-fetch"
        );
        // Now current again.
        assert_eq!(fetch_once(dir.path()), MaterializeOutcome::UpToDate);

        // A hand-deleted current module must also trigger a re-fetch.
        std::fs::remove_file(dir.path().join("greetlib/greet.kio")).expect("rm greet");
        assert_eq!(
            fetch_once(dir.path()),
            MaterializeOutcome::Fetched,
            "a missing module is not up to date"
        );
        assert!(dir.path().join("greetlib/greet.kio").exists(), "rewritten");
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
            format_fetch_report("greetlib", true, &preview["greetlib"]),
            "`greetlib` (path): would materialize\n  write greetlib/greet.kio\n",
        );
        assert!(!root.join("greetlib").exists());

        assert_eq!(fetch_once(root), MaterializeOutcome::Fetched);
        let module = root.join("greetlib/greet.kio");
        let obsolete = root.join("greetlib/obsolete.kio");
        let edited = b"this is an incomplete module header\n";
        let stale = b"this stale file also fails to parse\n";
        std::fs::write(&module, edited).unwrap();
        std::fs::write(&obsolete, stale).unwrap();
        let preview = PreparedFetch::new(root, None)
            .unwrap()
            .materialize(true)
            .unwrap();
        assert_eq!(
            format_fetch_report("greetlib", true, &preview["greetlib"]),
            "`greetlib` (path): would materialize\n  write greetlib/greet.kio\n  remove greetlib/obsolete.kio\n",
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
            format_fetch_report("greetlib", true, &preview["greetlib"]),
            "`greetlib` (path): up to date\n",
        );
    }

    #[test]
    fn fetch_preview_rejects_an_incompatible_output_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source = root.join("vendor/greetlib/nested");
        let blocked = root.join("greetlib/nested");
        let target = blocked.join("item.kio");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(root.join("greetlib")).unwrap();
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
            assert!(!root.join("greetlib/greet.kio").exists());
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
        assert!(!root.join("greetlib/greet.kio").exists());
    }

    #[test]
    fn dependency_commands_preserve_unselected_declared_path_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source_root = root.join("greetlib/vendor");
        std::fs::create_dir_all(&source_root).unwrap();
        let package = source_root.join("nested.pkg.kio");
        let original = "pkg nested;\n";
        std::fs::write(&package, original).unwrap();
        std::fs::write(source_root.join("item.kio"), "mod item;\n").unwrap();
        std::fs::write(
            root.join("second.dep.kio"),
            "dep second; source { path \"greetlib/vendor/nested.pkg.kio\"; }",
        )
        .unwrap();
        let selected = vec!["greetlib".to_owned()];
        assert_eq!(fetch_at(root, &selected, true), ExitCode::Dep);
        assert_eq!(fetch_at(root, &selected, false), ExitCode::Dep);
        assert_eq!(update_at(root, &selected, false), ExitCode::Dep);
        assert_eq!(clean_at(root, &selected), ExitCode::Dep);
        assert_eq!(std::fs::read_to_string(package).unwrap(), original);
        assert!(source_root.join("item.kio").is_file());
        assert!(!root.join("greetlib/greet.kio").exists());
    }

    #[test]
    fn dependency_commands_accept_a_separate_ancestor_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("demo");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(dir.path().join("source.pkg.kio"), "pkg source;\n").unwrap();
        std::fs::write(dir.path().join("entry.kio"), "mod entry;\n").unwrap();
        std::fs::write(root.join("demo.pkg.kio"), "pkg demo;\n").unwrap();
        std::fs::write(
            root.join("library.dep.kio"),
            "dep library; source { path \"../source.pkg.kio\"; }",
        )
        .unwrap();

        assert_eq!(fetch_at(&root, &[], true), ExitCode::Success);
        assert!(!root.join("library").exists());
        assert_eq!(fetch_at(&root, &[], false), ExitCode::Success);
        assert!(root.join("library/entry.kio").is_file());
        assert_eq!(update_at(&root, &[], false), ExitCode::Success);
        assert_eq!(clean_at(&root, &[]), ExitCode::Success);
        assert!(dir.path().join("entry.kio").is_file());
    }

    #[test]
    fn fetch_replaces_a_managed_entry_without_truncating_the_linked_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source = root.join("vendor/greetlib/greet.kio");
        let target = root.join("greetlib/greet.kio");
        std::fs::create_dir(root.join("greetlib")).unwrap();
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
        std::fs::create_dir(root.join("GREETLIB")).unwrap();
        std::fs::write(root.join("GREETLIB/nested.pkg.kio"), "pkg nested;").unwrap();
        std::fs::write(
            root.join("second.dep.kio"),
            "dep second; source { path \"GREETLIB/nested.pkg.kio\"; }",
        )
        .unwrap();
        let selection = BTreeSet::from(["greetlib".to_owned()]);
        let prepare = || PreparedFetch::new(root, Some(&selection)).unwrap();
        if root.join("greetlib").exists() {
            assert!(prepare().check_ownership(false).is_err());
        } else {
            let ownership = prepare().check_ownership(true).unwrap();
            assert!(
                ownership
                    .portability
                    .iter()
                    .any(|message| message.contains("GREETLIB"))
            );
            assert!(ownership.notices.is_empty());
            assert!(!root.join("greetlib").exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn clean_distinguishes_distinct_links_from_a_declared_source_access_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        write_path_dependency_consumer(root);
        let source_root = root.join("vendor/greetlib");
        let managed = root.join("greetlib");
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
            "dep greetlib; source { path \"greetlib/greetlib.pkg.kio\"; }",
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
            writes: Vec::new(),
            removals: Vec::new(),
            git: Some(crate::package_collection::DependencyGitSource {
                acquisition: GitAcquisition::CheckedOrigin,
                commit: commit.to_owned(),
                lock_path: Some("greetlib.lock.kio".into()),
            }),
        };
        assert_eq!(
            format_fetch_report("greetlib", true, &report),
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
