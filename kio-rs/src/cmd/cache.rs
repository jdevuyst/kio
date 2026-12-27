//! Package caches and shared Git downloads. Resolve all selectors before
//! removing anything and give previews the same plan as an actual command.
use crate::ast::{BuildBlock, BuildBlockCache};
use crate::cache::gc;
use crate::diagnostic::{ColorMode, style_pass};
use crate::exit_code::ExitCode;
use crate::pass::parser::parse_package_file;
use crate::path_display::report_path;
use inventory::{Inventory, Row};
use std::fs;
use std::path::{Path, PathBuf};

mod inventory;

const HELP: &str = "Usage: kio cache [<subcommand>]

Show cache locations, usage, cleanup estimates and next steps.

Subcommands:
  info NAME...   Show entries and their last use.
  path NAME...   Print selected absolute paths, one per line.
  gc NAME...     Collect stale entries or set one-time limits.
  clear NAME...  Remove the selected disposable caches.

Select pkg for this package or dep for shared Git downloads. Combine
disjoint names, for example `kio cache info pkg dep`. Use the names in
the report to narrow the selection, such as pkg/typed or dep/checkout.";

const NAMES: &str = "Names:
  pkg             Package caches, or one directory such as pkg/typed.
  dep             Shared Git repositories and extracted revisions.
  dep/repo        All local Git repositories, or dep/repo/<id>.
  dep/checkout    All checkouts, or dep/checkout/<id>[/<commit>].

Run `kio cache info pkg dep` to find exact names. Requests may combine
disjoint names. Removing downloads may require a network connection on
the next fetch and affects every project that shares the cache.";

const FOOTER: &str = "Options:
  -h, --help      Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success, 2 for usage,
40 for an unavailable package path, 1 for I/O errors or an unmet limit.
Package parsing errors keep their normal status.

See {base}/specs/cli.md#kio-cache-subcommand for full command behavior.";

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Action {
    Overview,
    Info,
    Path,
    Gc,
    Clear,
}

impl Action {
    fn help(self, prime: bool) {
        let page = match self {
            Self::Overview => HELP.to_owned(),
            Self::Info => format!(
                "Usage: kio cache info NAME...\n\nShow size, last use, cleanup estimates and commands.\n\n{NAMES}"
            ),
            Self::Path => format!(
                "Usage: kio cache path NAME...\n\nPrint each selected directory on a separate line, in request order.\n\n{NAMES}"
            ),
            Self::Clear => format!(
                "Usage: kio cache clear NAME... [--dry-run]\n\nRemove disposable data, including marked caches from other versions.\n  --dry-run       Preview without deleting files.\n\n{NAMES}"
            ),
            Self::Gc => format!(
                "Usage: kio cache gc NAME... [--dry-run] [--max-age AGE] [--max-size SIZE]\n\nCollect old entries, then evict least recently used entries if necessary.\n  --dry-run       Preview without deleting files.\n  --max-age AGE   Override retention, for example 12h or 30d.\n  --max-size SIZE Set one combined budget, for example 100MiB.\n\n{NAMES}"
            ),
        };
        crate::help::print(&format!("{page}\n\n{FOOTER}"), prime);
    }

    fn writes(self) -> bool {
        matches!(self, Self::Clear | Self::Gc)
    }
}

struct Request {
    action: Action,
    names: Vec<String>,
    dry: bool,
    age: Option<Limit>,
    budget: Option<Limit>,
}

// Keep the requested unit for the report. The rounded estimates used
// for elapsed time and disk usage can misstate an eviction threshold.
struct Limit {
    value: u64,
    label: String,
}

fn quantity(value: &str, age: bool) -> Result<Limit, String> {
    let digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let (amount, unit) = value.split_at(digits);
    let scale = match (age, unit) {
        (true, "s") | (false, "B") => 1,
        (true, "m") => 60,
        (true, "h") => 3600,
        (true, "d") => 86400,
        (false, "KiB") => 1 << 10,
        (false, "MiB") => 1 << 20,
        (false, "GiB") => 1 << 30,
        (false, "TiB") => 1 << 40,
        _ => {
            return Err(if age {
                "expected an age such as 30d (s, m, h, d)"
            } else {
                "expected a size such as 100MiB (B, KiB, MiB, GiB, TiB)"
            }
            .to_owned());
        }
    };
    let n = amount
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
        .ok_or_else(|| format!("invalid limit {:?}", value))?;
    let space = if age { "" } else { " " };
    Ok(Limit {
        value: n,
        label: format!("{amount}{space}{unit}"),
    })
}

fn parse(args: &[String]) -> Result<Request, String> {
    let action = match args.first().map(String::as_str) {
        None | Some("-h" | "--help") => Action::Overview,
        Some("info") => Action::Info,
        Some("path") => Action::Path,
        Some("clear") => Action::Clear,
        Some("gc") => Action::Gc,
        Some(other) => return Err(format!("unknown cache operation {other:?}")),
    };
    let mut request = Request {
        action,
        names: vec![],
        dry: false,
        age: None,
        budget: None,
    };
    if args.iter().any(|s| matches!(s.as_str(), "-h" | "--help")) {
        return Ok(request);
    }
    if action == Action::Overview {
        request.names = vec!["pkg".to_owned(), "dep".to_owned()];
        return Ok(request);
    }
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        let (flag, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(f, v)| (f, Some(v)));
        match flag {
            "--dry-run" if action.writes() && inline.is_none() && !request.dry => {
                request.dry = true
            }
            "--max-age" | "--max-size" if action == Action::Gc => {
                let value = inline
                    .or_else(|| args.next().map(String::as_str))
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                let is_age = flag == "--max-age";
                let slot = if is_age {
                    &mut request.age
                } else {
                    &mut request.budget
                };
                if slot.replace(quantity(value, is_age)?).is_some() {
                    return Err(format!("repeated {flag}"));
                }
            }
            _ if matches!(arg.split('/').next(), Some("pkg" | "dep"))
                && arg.split('/').all(|s| !s.is_empty()) =>
            {
                if request.names.iter().any(|other| overlap(other, arg)) {
                    return Err(format!("repeated or overlapping cache name {arg:?}"));
                }
                request.names.push(arg.clone());
            }
            _ => return Err(format!("unknown cache name or option {arg:?}")),
        }
    }
    if request.names.is_empty() {
        return Err("specify a cache name such as pkg or dep".to_owned());
    }
    Ok(request)
}

fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = (Path::new(a), Path::new(b));
    a.starts_with(b) || b.starts_with(a)
}

pub fn run(args: &[String]) -> ExitCode {
    run_in_mode(args, false)
}

pub(crate) fn run_in_mode(args: &[String], prime_only: bool) -> ExitCode {
    let request = match parse(args) {
        Ok(request) => request,
        Err(message) => {
            eprintln!(
                "error: {message}. Run `{} cache --help`.",
                if prime_only { "kio-prime" } else { "kio" }
            );
            return ExitCode::Usage;
        }
    };
    if request.names.is_empty() {
        request.action.help(prime_only);
        return ExitCode::Success;
    }
    match std::env::current_dir() {
        Ok(cwd) => execute(&cwd, request),
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            ExitCode::Internal
        }
    }
}

fn package_only(root: &Path, action: Action) -> ExitCode {
    execute(
        root,
        Request {
            action,
            names: vec!["pkg".to_string()],
            dry: false,
            age: None,
            budget: None,
        },
    )
}

pub fn clear_at(root: &Path) -> ExitCode {
    package_only(root, Action::Clear)
}
pub fn path_at(root: &Path) -> ExitCode {
    package_only(root, Action::Path)
}
pub fn gc_at(root: &Path) -> ExitCode {
    package_only(root, Action::Gc)
}

struct Store {
    name: &'static str,
    root: PathBuf,
    data: Inventory,
}

fn execute(cwd: &Path, request: Request) -> ExitCode {
    let want = |name: &str| {
        request
            .names
            .iter()
            .any(|s| s.split('/').next() == Some(name))
    };
    let mut roots = Vec::new();
    let mut notes = Vec::new();
    if want("pkg") {
        match load_build_block(cwd) {
            Err(LocateError::Missing) if request.action == Action::Overview => {
                notes.push("pkg    outside a package")
            }
            Err(e) if request.action == Action::Path => return e.report_build(cwd),
            Err(e) => return e.report_usage(cwd),
            Ok((_, block)) => match block.as_ref().and_then(|b| b.cache.as_ref()) {
                Some(BuildBlockCache::Path { path, .. }) => {
                    let cache = crate::cache::package_check::resolve_cache_root(cwd, path);
                    if let Err(message) =
                        crate::output_layout::Layout::default().validate_cache(cwd, &cache)
                    {
                        eprintln!("error: {message}");
                        return ExitCode::Build;
                    }
                    roots.push(("pkg", cache));
                }
                _ if request.action == Action::Path => {
                    eprintln!("error: package caching is disabled");
                    return ExitCode::Build;
                }
                _ => notes.push("pkg    no cache configured"),
            },
        }
    }
    if want("dep") {
        match crate::git_dep::store::root() {
            Ok(root) => {
                if request.action.writes()
                    && let Err(message) =
                        crate::output_layout::Layout::validate_downloads(None, &root)
                {
                    eprintln!("error: {message}");
                    return ExitCode::Build;
                }
                roots.push(("dep", root));
            }
            Err(_) if request.action == Action::Overview => {
                notes.push("dep    cache location unavailable")
            }
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::Internal;
            }
        }
    }
    roots.sort_by_key(|(name, _)| {
        request
            .names
            .iter()
            .position(|s| s.split('/').next() == Some(*name))
    });
    let now = gc::now_secs();
    let inventory = super::progress::during("Inspecting caches", || {
        roots
            .into_iter()
            .map(|(name, root)| {
                // Root paths are usable even before a first build or download.
                let data = if request.action == Action::Path
                    && !request
                        .names
                        .iter()
                        .any(|s| s.starts_with(&format!("{name}/")))
                {
                    Inventory::default()
                } else if name == "pkg" {
                    Inventory::package(
                        &root,
                        now,
                        request.age.as_ref().map(|age| age.value),
                        &request.names,
                        request.action == Action::Path,
                    )?
                } else {
                    Inventory::downloads(
                        &root,
                        now,
                        request.age.as_ref().map(|age| age.value),
                        &request.names,
                        request.action == Action::Path,
                    )?
                };
                Ok(Store { name, root, data })
            })
            .collect::<std::io::Result<Vec<_>>>()
    });
    let stores = match inventory {
        Ok(stores) => stores,
        Err(e) => {
            eprintln!("error: cannot inspect cache: {e}");
            return ExitCode::Internal;
        }
    };
    let mut selected = Vec::new();
    let mut paths = Vec::new();
    for selector in &request.names {
        let Some(store) = stores
            .iter()
            .find(|s| selector.split('/').next() == Some(s.name))
        else {
            if selector.contains('/') {
                eprintln!("error: cache {selector:?} is unavailable");
                return ExitCode::Usage;
            }
            continue;
        };
        let whole = *selector == store.name;
        if whole {
            paths.push(&store.root);
        }
        let mut found = whole || matches!(selector.as_str(), "dep/repo" | "dep/checkout");
        for row in &store.data.rows {
            if !matches_row(selector, row) {
                continue;
            }
            found = true;
            if selected.iter().any(|other: &&Row| other.dir == row.dir) {
                eprintln!("error: overlapping cache selections include {}", row.name);
                return ExitCode::Usage;
            }
            selected.push(row);
            if !whole {
                paths.push(&row.dir);
            }
        }
        if !found {
            eprintln!(
                "error: unknown or ambiguous cache {selector:?}. Run `kio cache info {}` for names.",
                store.name
            );
            return ExitCode::Usage;
        }
    }
    if request.action == Action::Path {
        for path in paths {
            println!("{}", path.display());
        }
        return ExitCode::Success;
    }
    for note in notes {
        println!("{note}");
    }
    if stores.is_empty() {
        return ExitCode::Success;
    }
    if request.action.writes() {
        return match cleanup(&request, &stores, &selected) {
            Ok(true) => ExitCode::Success,
            Ok(false) => ExitCode::Internal,
            Err(e) => {
                eprintln!("error: cannot remove cache data: {e}");
                ExitCode::Internal
            }
        };
    }
    for store in &stores {
        let rows = selected
            .iter()
            .copied()
            .filter(|r| r.name.starts_with(store.name))
            .collect::<Vec<_>>();
        report(store, &rows, request.action == Action::Info, now);
    }
    ExitCode::Success
}

fn matches_row(selector: &str, row: &Row) -> bool {
    // Accept a longer unambiguous prefix, including the full on-disk ID.
    let mut short = row.name.split('/');
    let mut full = row.full.split('/');
    for part in selector.split('/') {
        let (Some(min), Some(max)) = (short.next(), full.next()) else {
            return false;
        };
        if !part.starts_with(min) || !max.starts_with(part) {
            return false;
        }
    }
    true
}

fn bytes(n: u64) -> String {
    for (scale, unit) in [
        (1 << 40, "TiB"),
        (1 << 30, "GiB"),
        (1 << 20, "MiB"),
        (1024, "KiB"),
    ] {
        if n >= scale {
            return format!("{:.1} {unit}", n as f64 / scale as f64);
        }
    }
    format!("{n} B")
}

fn interval(n: u64) -> String {
    if n >= 86400 {
        format!("{}d", n / 86400)
    } else if n >= 3600 {
        format!("{}h", n / 3600)
    } else if n >= 60 {
        format!("{}m", n / 60)
    } else {
        format!("{n}s")
    }
}

fn policy(name: &str) -> &'static str {
    if name == "pkg" {
        "3d before each cache’s last successful use"
    } else {
        "30d since last use by any project"
    }
}

fn report(store: &Store, rows: &[&Row], detail: bool, now: u64) {
    let color = ColorMode::for_stdout();
    let name = store.name;
    let total = rows.iter().map(|row| row.bytes()).sum();
    let stale = rows.iter().map(|row| row.reclaimable()).sum();
    println!(
        "{}  {}    {}",
        style_pass(name, color),
        bytes(total),
        report_path(&store.root)
    );
    if detail {
        for row in rows {
            let used = row
                .last
                .or_else(|| row.entries.iter().map(|e| e.last).max())
                .map_or_else(
                    || "no recorded use".to_owned(),
                    |last| format!("used {} ago", interval(now.saturating_sub(last))),
                );
            println!(
                "  {}  {}    {}    {}",
                style_pass(&row.name, color),
                bytes(row.bytes()),
                row.description,
                used
            );
            if row.entries.iter().any(|e| !e.eligible) && row.marked {
                println!("    GC leaves entries with an unknown layout or an active write alone.");
            }
            if row.reclaimable() > 0 {
                println!("    {} collectible", bytes(row.reclaimable()));
            }
        }
    }
    if !store.data.other.is_empty() {
        let other = store.data.other.iter().map(|(_, size)| size).sum();
        println!(
            "  Other  {}    {} unrelated paths, left untouched",
            bytes(other),
            store.data.other.len()
        );
        if detail {
            for (path, size) in &store.data.other {
                println!("    {}  {}", bytes(*size), report_path(path));
            }
        }
        if other >= 1 << 20 {
            eprintln!(
                "warning: {name} contains {} of unrelated files",
                bytes(other)
            );
        }
    }
    println!("  GC  {} collectible · {}", bytes(stale), policy(name));
    if name == "dep" {
        println!("  No automatic collection. Removing downloads can require network access later.");
    } else {
        if detail {
            let previous = store.data.previous.map_or_else(
                || "none recorded".to_owned(),
                |t| format!("{} ago", interval(now.saturating_sub(t))),
            );
            println!("  Last successful collection  {previous}");
        }
        let when = match store.data.next {
            Some(t) if t > now => format!(
                "on the first successful use in {} or later",
                interval(t - now)
            ),
            _ => "on the next successful use".to_owned(),
        };
        println!("  Next automatic collection  {when}");
    }
    let target = if detail && !rows.is_empty() {
        rows.iter()
            .filter(|r| r.reclaimable() > 0)
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        name.to_owned()
    };
    if !detail {
        println!("  kio cache info {name}");
    }
    if stale > 0 {
        println!("  kio cache gc {target}");
    }
    if detail
        && let Some(largest) = rows
            .iter()
            .filter(|r| r.bytes() > 0)
            .max_by_key(|r| r.bytes())
    {
        println!("  kio cache clear {}", largest.name);
    }
    println!();
}

fn cleanup(request: &Request, stores: &[Store], rows: &[&Row]) -> std::io::Result<bool> {
    for store in stores {
        gc::protect_store_access(&store.root, rows.iter().map(|row| row.dir.clone()))?;
    }
    let clear = request.action == Action::Clear;
    let budget = request.budget.as_ref().map(|limit| limit.value);
    let mut entries = rows
        .iter()
        .flat_map(|row| row.entries.iter().map(move |e| (*row, e)))
        .collect::<Vec<_>>();
    entries.sort_by(|(_, a), (_, b)| {
        b.stale
            .cmp(&a.stale)
            .then(a.last.cmp(&b.last))
            .then(a.path.cmp(&b.path))
    });
    let before: u64 = entries.iter().map(|(_, e)| e.bytes).sum();
    let mut left = before;
    let mut age_bytes = 0;
    let mut plan = Vec::new();
    for (row, entry) in entries {
        if clear || entry.stale || (entry.eligible && budget.is_some_and(|limit| left > limit)) {
            left -= entry.bytes;
            if entry.stale {
                age_bytes += entry.bytes;
            }
            plan.push((row, entry));
        }
    }
    if !request.dry {
        super::progress::during("Removing cache entries", || -> std::io::Result<()> {
            for row in rows {
                if clear && row.marked {
                    if crate::cache::metadata::Marker::read(&row.dir)?.is_none() {
                        return Err(std::io::Error::other("cache marker disappeared"));
                    }
                    if row.clear_whole {
                        fs::remove_dir_all(&row.dir)?;
                    }
                }
            }
            for (row, entry) in &plan {
                if !(clear && row.clear_whole) {
                    if entry.path.symlink_metadata()?.is_dir() {
                        fs::remove_dir_all(&entry.path)?;
                    } else {
                        fs::remove_file(&entry.path)?;
                    }
                    if clear && row.marked && entry.path != row.dir {
                        // A mixed family keeps its marker and unrelated entries.
                        for parent in entry.path.ancestors().skip(1) {
                            if parent == row.dir || fs::remove_dir(parent).is_err() {
                                break;
                            }
                        }
                    }
                }
                if let Some(stamp) = &entry.stamp {
                    let _ = fs::remove_file(stamp);
                }
            }
            if request.action == Action::Gc
                && request.names.iter().any(|n| n == "pkg")
                && let Some(store) = stores.iter().find(|s| s.name == "pkg" && s.root.is_dir())
            {
                gc::collected(&store.root).map_err(std::io::Error::other)?;
            }
            Ok(())
        })?;
    }
    let command = if clear { "clear" } else { "gc" };
    let title = if request.dry { "Preview" } else { "Cache" };
    println!("{}  {command}", style_pass(title, ColorMode::for_stdout()));
    for store in stores {
        let includes = |row: &Row| row.name.split('/').next() == Some(store.name);
        let size = rows
            .iter()
            .filter(|r| includes(r))
            .map(|r| r.bytes())
            .sum::<u64>();
        let removed = plan
            .iter()
            .filter(|(r, _)| includes(r))
            .map(|(_, e)| e.bytes)
            .sum::<u64>();
        if !clear {
            let age = request.age.as_ref().map_or_else(
                || policy(store.name).to_string(),
                |age| format!("{} since last use", age.label),
            );
            println!("  {}  {age}", store.name);
        }
        if removed > 0 {
            let by_age: u64 = plan
                .iter()
                .filter(|(r, e)| includes(r) && e.stale)
                .map(|(_, e)| e.bytes)
                .sum();
            let reason = if !clear && request.budget.is_some() {
                format!(
                    "  ({} by age, {} for size)",
                    bytes(by_age),
                    bytes(removed - by_age)
                )
            } else {
                String::new()
            };
            println!(
                "  {}  {} → {}{reason}",
                style_pass(store.name, ColorMode::for_stdout()),
                bytes(size),
                bytes(size - removed)
            );
        }
        if store.name == "dep" {
            for (r, _) in plan.iter().filter(|(r, _)| includes(r)) {
                println!("    {}", r.name);
            }
            if removed > 0 {
                println!("  Shared downloads may need network access again.");
            }
        }
    }
    if plan.is_empty() {
        println!(
            "  {}",
            if before == 0 {
                "already empty"
            } else {
                "no eligible entries"
            }
        );
    } else {
        let operation = match (request.dry, clear) {
            (true, _) => "would remove",
            (false, true) => "cleared",
            (false, false) => "garbage-collected",
        };
        println!(
            "  {operation} {} entries · {}",
            plan.len(),
            bytes(before - left)
        );
        if !clear && request.budget.is_some() {
            println!(
                "  Age {} · additional for size {}",
                bytes(age_bytes),
                bytes(before - left - age_bytes)
            );
        }
    }
    if let Some(limit) = &request.budget {
        println!(
            "  Combined limit {} · remaining {}",
            limit.label,
            bytes(left)
        );
        if left > limit.value {
            eprintln!(
                "error: {} over the limit. Unknown layouts and recent temporary writes cannot be collected.",
                bytes(left - limit.value)
            );
            return Ok(false);
        }
    }
    Ok(true)
}

/// Discovery failures depend on the command; parser and I/O categories do not.
pub(crate) enum LocateError {
    Missing,
    Multiple(Vec<PathBuf>),
    Io(std::io::Error),
    Read(PathBuf, std::io::Error),
    Parse(PathBuf, String, Box<crate::error::Error>),
}

impl LocateError {
    /// Print a diagnostic and return the exit code for callers that
    /// treat missing or ambiguous package discovery as a build error.
    pub(crate) fn report_build(&self, package_root: &Path) -> ExitCode {
        self.report(package_root, ExitCode::Build, "this operation requires")
    }

    /// Print a diagnostic and return the exit code for callers that
    /// treat missing or ambiguous package discovery as a usage error.
    fn report_usage(&self, package_root: &Path) -> ExitCode {
        self.report(package_root, ExitCode::Usage, "selecting `pkg` requires")
    }

    fn report(&self, package_root: &Path, missing_tier: ExitCode, missing_hint: &str) -> ExitCode {
        match self {
            LocateError::Missing => {
                eprintln!(
                    "error: no `<name>.pkg.kio` in {} — {missing_hint} a package directory; run `kio init` to scaffold one (see {})",
                    report_path(package_root),
                    crate::documentation_help("{base}/specs/package.md#package-file")
                );
                missing_tier
            }
            LocateError::Multiple(paths) => {
                eprintln!(
                    "error: multiple `*.pkg.kio` files at the package root; expected exactly one"
                );
                for p in paths {
                    eprintln!("  {}", report_path(p));
                }
                missing_tier
            }
            LocateError::Io(e) => {
                eprintln!("error: reading {}: {e}", report_path(package_root));
                ExitCode::Internal
            }
            LocateError::Read(path, e) => {
                eprintln!("error: cannot read {}: {e}", report_path(path));
                ExitCode::Internal
            }
            LocateError::Parse(path, source, error) => {
                super::check::eprint_error(path, source, error);
                ExitCode::Parse
            }
        }
    }
}

/// Locate the package's `<name>.pkg.kio` at `package_root`,
/// parse it, and return its path plus the parsed `build { ... }`
/// block (`None` when the file declares none). Subdirs are not
/// searched — the package file lives at the package root per
/// `specs/package.md` § Package file.
///
/// `kio cache` parses the package file standalone rather than
/// running the full build pipeline: it only needs the build block's
/// `cache` field, not a typecheck.
pub(crate) fn load_build_block(
    package_root: &Path,
) -> Result<(PathBuf, Option<BuildBlock>), LocateError> {
    use crate::package_collection::{PackageFileError, find_package_file};

    let path = find_package_file(package_root).map_err(|error| match error {
        PackageFileError::Missing => LocateError::Missing,
        PackageFileError::Multiple(paths) => LocateError::Multiple(paths),
        PackageFileError::Io(error) => LocateError::Io(error),
    })?;
    let stem = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(crate::file_kind::package_stem)
        .map(|s| s.to_owned());
    let source = fs::read_to_string(&path).map_err(|e| LocateError::Read(path.clone(), e))?;
    let package = parse_package_file(&source, stem.as_deref())
        .map_err(|error| LocateError::Parse(path.clone(), source, Box::new(error)))?;
    Ok((path, package.build))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("kio-cache-clear-unit-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// Drop helper — recursively remove a temp tree even if the test
    /// panics.
    struct TempTree(PathBuf);
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Write a `<name>.pkg.kio` at `root` carrying a `build { ... }`
    /// block with the given body (the `cache` / `target` lines).
    fn write_pkg(root: &Path, build_body: &str) {
        let src = format!("pkg pkg;\n\nbuild {{\n{build_body}}}\n");
        fs::write(root.join("pkg.pkg.kio"), src).unwrap();
    }

    /// `cache ();` — clear exits 0 with the "no cache configured"
    /// message; no filesystem state is touched.
    #[test]
    fn disabled_cache_succeeds_with_no_cache_configured_message() {
        let root = TempTree(temp_dir());
        write_pkg(&root.0, "  cache ();\n  target js { out \"out/\"; }\n");
        assert_eq!(clear_at(&root.0), ExitCode::Success);
    }

    /// A package file with no `build { ... }` block — clear exits 0
    /// with the "no cache configured" message.
    #[test]
    fn no_build_block_succeeds_with_no_cache_configured_message() {
        let root = TempTree(temp_dir());
        fs::write(root.0.join("pkg.pkg.kio"), "pkg pkg;\n").unwrap();
        assert_eq!(clear_at(&root.0), ExitCode::Success);
    }

    /// Cache directory absent: clear exits 0 with the
    /// "already empty" message. Same shape as a build that never
    /// ran.
    #[test]
    fn missing_cache_dir_succeeds() {
        let root = TempTree(temp_dir());
        write_pkg(
            &root.0,
            "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
        );
        assert_eq!(clear_at(&root.0), ExitCode::Success);
    }

    /// Empty cache directory: clear exits 0 with the "already empty"
    /// message; the directory stays.
    #[test]
    fn empty_cache_dir_succeeds_and_preserves_dir() {
        let root = TempTree(temp_dir());
        write_pkg(
            &root.0,
            "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
        );
        let cache = root.0.join(".cache");
        fs::create_dir_all(&cache).unwrap();
        assert_eq!(clear_at(&root.0), ExitCode::Success);
        assert!(cache.is_dir(), "cache dir should survive an empty clear");
    }

    /// Populated cache directory: contents are removed; the rlib
    /// subdir and the cache root's `.gitignore` survive.
    #[test]
    fn populated_cache_dir_is_cleared_preserving_rlib_and_gitignore() {
        let root = TempTree(temp_dir());
        write_pkg(
            &root.0,
            "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
        );
        let cache = root.0.join(".cache");
        fs::create_dir_all(cache.join("enriched-ir")).unwrap();
        fs::write(cache.join("enriched-ir/entry.bin"), b"stale").unwrap();
        fs::create_dir_all(cache.join("doc")).unwrap();
        fs::write(cache.join("doc/entry.bin"), b"stale").unwrap();
        fs::create_dir_all(cache.join("rlib/v1")).unwrap();
        fs::write(cache.join("rlib/v1/keep.bin"), b"keepme").unwrap();
        fs::write(cache.join(".gitignore"), "*\n!.gitignore\n").unwrap();

        for family in ["enriched-ir", "doc"] {
            fs::write(
                cache.join(family).join(".kio-cache.json"),
                r#"{"format":"kio-disposable-cache-v1","layout":"files-v1","description":"test"}"#,
            )
            .unwrap();
        }
        assert_eq!(clear_at(&root.0), ExitCode::Success);

        assert!(
            !cache.join("enriched-ir").exists(),
            "enriched-ir/ should be cleared"
        );
        assert!(!cache.join("doc").exists(), "doc/ should be cleared");
        assert!(cache.join("rlib").is_dir(), "rlib/ must be preserved");
        assert!(
            cache.join("rlib/v1/keep.bin").is_file(),
            "rlib/ contents must be preserved"
        );
        assert!(
            cache.join(".gitignore").is_file(),
            ".gitignore must be preserved"
        );
    }

    /// Package file absent: clear exits with the usage code (2)
    /// and a message pointing at the package-directory requirement.
    #[test]
    fn missing_package_file_exits_usage() {
        let root = TempTree(temp_dir());
        // No package file in the dir.
        assert_eq!(clear_at(&root.0), ExitCode::Usage);
    }

    #[test]
    fn malformed_package_has_the_same_parse_category_for_every_operation() {
        let root = TempTree(temp_dir());
        write_pkg(&root.0, "  cache \"cache\"; target js { out 17 }\n");
        let cache = root.0.join("cache");
        fs::create_dir(&cache).unwrap();
        fs::write(cache.join("keep"), "unchanged").unwrap();
        for operation in [clear_at, path_at, gc_at] {
            assert_eq!(operation(&root.0), ExitCode::Parse);
            assert_eq!(fs::read_to_string(cache.join("keep")).unwrap(), "unchanged");
            assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);
        }
    }

    #[test]
    fn cache_edits_need_a_name() {
        for op in ["info", "path", "clear", "gc"] {
            assert_eq!(run(&[op.to_owned()]), ExitCode::Usage);
        }
    }

    /// `kio cache <unknown>` exits with the usage code.
    #[test]
    fn cache_with_unknown_subcommand_exits_usage() {
        assert_eq!(run(&["bogus".to_owned()]), ExitCode::Usage);
    }

    /// `kio cache --help` and `kio cache -h` both succeed.
    #[test]
    fn cache_help_succeeds() {
        assert_eq!(run(&["--help".to_owned()]), ExitCode::Success);
        assert_eq!(run(&["-h".to_owned()]), ExitCode::Success);
    }

    /// `kio cache clear --help` succeeds. The flag is recognized
    /// before the no-arguments check.
    #[test]
    fn cache_clear_help_succeeds() {
        assert_eq!(
            run(&["clear".to_owned(), "--help".to_owned()]),
            ExitCode::Success
        );
        assert_eq!(
            run(&["clear".to_owned(), "-h".to_owned()]),
            ExitCode::Success
        );
    }

    /// `kio cache clear <extra-arg>` exits with the usage code.
    #[test]
    fn cache_clear_with_positional_args_exits_usage() {
        assert_eq!(
            run(&["clear".to_owned(), "unexpected".to_owned()]),
            ExitCode::Usage
        );
    }

    /// `kio cache path` on a package whose build block declares a
    /// `cache "<path>";` directive exits 0 and prints the absolute
    /// path. The directory need not exist (a never-built package
    /// still has a well-defined would-be path).
    #[test]
    fn path_succeeds_for_configured_cache() {
        let root = TempTree(temp_dir());
        write_pkg(
            &root.0,
            "  cache \".cache/\";\n  target js { out \"out/\"; }\n",
        );
        assert_eq!(path_at(&root.0), ExitCode::Success);
    }

    /// `kio cache path` against `cache ();` exits with the build-
    /// error category — printing nothing would be ambiguous, the
    /// loud signal lets a CI script branch on the exit code.
    #[test]
    fn path_exits_build_for_disabled_cache() {
        let root = TempTree(temp_dir());
        write_pkg(&root.0, "  cache ();\n  target js { out \"out/\"; }\n");
        assert_eq!(path_at(&root.0), ExitCode::Build);
    }

    /// `kio cache path` against a package file with no
    /// `build { ... }` block exits at the build-error tier (40) —
    /// there is no cache directory to name.
    #[test]
    fn path_exits_build_for_no_build_block() {
        let root = TempTree(temp_dir());
        fs::write(root.0.join("pkg.pkg.kio"), "pkg pkg;\n").unwrap();
        assert_eq!(path_at(&root.0), ExitCode::Build);
    }

    /// `kio cache path` without a package file at the package root
    /// exits at the build-error tier (40), matching `kio build`'s
    /// missing-marker shape.
    #[test]
    fn path_exits_build_for_missing_package_file() {
        let root = TempTree(temp_dir());
        assert_eq!(path_at(&root.0), ExitCode::Build);
    }

    /// `kio cache path --help` and `-h` both succeed.
    #[test]
    fn cache_path_help_succeeds() {
        assert_eq!(
            run(&["path".to_owned(), "--help".to_owned()]),
            ExitCode::Success
        );
        assert_eq!(
            run(&["path".to_owned(), "-h".to_owned()]),
            ExitCode::Success
        );
    }

    /// `kio cache path <extra-arg>` exits with the usage code.
    #[test]
    fn cache_path_with_positional_args_exits_usage() {
        assert_eq!(
            run(&["path".to_owned(), "unexpected".to_owned()]),
            ExitCode::Usage
        );
    }
}
