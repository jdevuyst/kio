#![forbid(dead_code)]

//! Embed the Kio compiler through [`api`].
//!
//! ```
//! # #[cfg(all(feature = "surface", feature = "cli", not(target_arch = "wasm32")))]
//! # fn main() -> Result<(), kio_lang::api::Error> {
//! use kio_lang::api::{compile, typecheck, Sources};
//! use std::path::Path;
//!
//! let files = [
//!     ("app.pkg.kio", r#"pkg app; bridge { api } build {
//!         target (js, "web") { out "out/web"; }
//!     }"#),
//!     ("api.kio", "mod api; pub fn run() -> . { () }"),
//! ];
//! let sources = Sources::from_files(files)?;
//! let report = typecheck(&sources)?;
//! assert!(report.warnings().is_empty());
//! let package = compile(&sources, Path::new("app.pkg.kio"), "web")?;
//! assert!(package.files().iter().any(|file| file.path() == Path::new("package.json")));
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "surface", feature = "cli", not(target_arch = "wasm32"))))]
//! # fn main() {}
//! ```
//!
//! The example uses the supported application interface described under
//! [API stability](#api-stability).
//!
//! ## API stability
//!
//! [`api`] is the supported application-facing interface for native builds
//! with the `surface` and `cli` features, which are enabled by default. From
//! its first release, compatible Cargo versions preserve its documented API
//! and behavior, including the public types reached through its signatures.
//! Diagnostics retain their documented structure. Wording and the set of
//! diagnostics or highlight classes may evolve as compiler tooling improves.
//!
//! Public interfaces elsewhere in this crate expose evolving compiler
//! implementation details. Applications that depend on those details should
//! pin the compiler crate version. Kio source syntax, command-line interfaces,
//! and generated host APIs have their own compatibility contracts.
//!
//! ## Compiler front ends
//!
//! Two binary front-ends share the bulk of the compiler:
//!
//! - `kio` — the regular Kio compiler (compiles full Kio). Built
//!   under `--features surface`; runs `op_fold`, `desugar`, and `label_elab`
//!   for surface lowering and `typecheck_full` for the elaboration-aware
//!   typer. `pass::substitute` materializes its records, then `prime::typer`
//!   validates and canonicalizes the resulting Prime artifact.
//! - `kio-prime` — only accepts Kio'; rejects every surface-only
//!   form during the Surface → Prime walk with a parse error.
//!   Built under `--features prime`; pulls in `prime::lower` and
//!   `prime::pipeline`, then uses the same standalone `prime::typer`
//!   validator (which routes through the shared `typecheck_core`
//!   machinery via the `Typer<Prime>` dispatch trait). Useful as a
//!   Kio'-shaped reference and to gate test goldens that claim
//!   Kio'-ness.
//!
//! Both call [`run`] with the same argv slice, differing only in the
//! `prime_only` flag. See `src/main.rs` and `src/bin/kio-prime.rs` for
//! the thin entry shells.
//!
//! ## Module layout
//!
//! Shared (always compiled):
//!
//! - [`pass::lexer`] and [`pass::parser`] produce a `Module<Surface>`.
//!   Each [`pass::lexer::Token`] carries leading comments and newlines
//!   so the formatter can preserve them across a round trip.
//! - [`pass::resolve`] — name resolution. `Package::build`,
//!   `resolve_imports`, `check_no_value_cycles`, and the in-body
//!   `Resolver` are all phase-polymorphic (the resolver via the
//!   `ResolvePhase` bound), so the kio-prime pipeline runs the
//!   resolver against `Module<Prime>` directly while the kio binary
//!   uses `Module<Lowered>`.
//! - `pass::alpha_normalize` gives lexical type binders stable identities
//!   before either checking path runs.
//! - [`pass::typecheck_core`] shares synthesis and checking across phases.
//!   The `Typer<P>` trait dispatches recursive `synth_expr` and
//!   `check_value_against` calls through `LoweredTyper` or `PrimeTyper`.
//! - [`pipeline`] — the `Pipeline` trait the check / build / fmt
//!   drivers dispatch through.
//! - [`pass::structural_recovery`] — post-validation `Module<Prime>` →
//!   `Module<Enriched>` pass: collapses right-leaning intrinsic
//!   chains into the enriched IR's n-ary structural nodes for optimization.
//! - [`pass::route`] — post-`structural_recovery`
//!   `Module<Enriched>` → `Module<Routed>` pass: folds the
//!   package's resolution context (host-fn / module-fn /
//!   selective import / qualified import / newtype tables) into
//!   pre-classified `Expr::Low*` call nodes. Host backends consume
//!   `Module<Routed>` directly.
//! - [`pass::capabilities`] records closure captures before analyzing
//!   function lifetimes. Capturing a parameter can make it escape
//!   even if the closure only invokes it.
//! - [`backends::js::emit`] — JS backend, consuming `Module<Routed>` (the
//!   post-resolution-lowering IR). [`backends::kio_prime`] — Kio'-emit
//!   backend, consuming `Module<Prime>` directly (it re-emits Kio'
//!   source, which the enriched IR is not).
//! - [`pretty`], `cmd::fmt` and [`doc`] implement the canonical style in
//!   [`specs/style.md`](../../specs/style.md), including leading commas
//!   in multiline argument lists and a separate first import block
//!   for `__intrinsics__`.
//!
//! Full-Kio-only (compiled under `--features surface`):
//!
//! - [`pass::op_fold`] — folds surface operator chains before desugaring.
//! - [`pass::desugar`] — Surface → Desugared (strips `Expr::Tuple`,
//!   `Expr::FnPlaceholder`).
//! - [`pass::label_elab`] — Desugared → Lowered (strips `Item::Labels`).
//! - [`pass::typecheck_full`] — elaboration-aware Kio typer; records
//!   surface-form rewrites and inferred completions while checking Lowered,
//!   then `substitute_package` bakes them into the AST at the Lowered → Prime
//!   transition and `prime::typer` validates and canonicalizes the result.
//! - [`pass::substitute`] — Lowered → Prime substitution that consumes
//!   `Elaborations`.
//! - [`pass::full`] — `Pipeline for FullPipeline`.
//!
//! Shared Prime lowering and validation:
//!
//! - [`prime::typer`] — standalone Kio'-only typer entry point
//!   plus the `PrimeTyper` impl of `Typer<Prime>`; it bakes the narrow
//!   call/lambda completion table before returning checked Prime.
//! - `prime::canonical` — capture-avoiding statement-spine normalization
//!   applied to checked Prime.
//! - [`prime::lower`] — strict Surface → Prime conversion for fresh
//!   artifacts and the Prime front end. Surface-only forms are parse errors.
//!
//! Kio-prime front end (compiled under `--features prime`):
//!
//! - [`prime::pipeline`] — `Pipeline for PrimePipeline`.

#![forbid(unsafe_code)]

#[macro_use]
mod par;
mod timing;

#[cfg(all(feature = "surface", feature = "cli", not(target_arch = "wasm32")))]
pub mod api;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod ast;
pub(crate) mod build_target;
#[cfg(all(feature = "surface", feature = "cli"))]
pub(crate) mod builtin_docs;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod codes;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod comptime;
pub(crate) mod config_fields;
// `package_collection` holds core type definitions and the workspace-walk
// cluster used by the CLI drivers while keeping pure types available
// with `cli` off.
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod package_collection;
// `doc` / `doc_entry` are the pure doc-comment AST (`DocComment`,
// `DocBlock`, …) the pretty-printer and the Kiodoc renderer both
// consume; they carry no fs / process, so they stay core.
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod diagnostic;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod doc;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod doc_entry;
mod doc_markup;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod error;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod exit_code;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod file_kind;
// `git_dep` resolves a `source { git; ref }` dependency: it drives `git`
// to clone into the per-user cache and check out the locked / resolved
// commit, then writes the per-dependency `<local>.lock.kio` pin. Runs at
// the same command-level materialization step as `package_collection`,
// so it is `cli`-gated alongside it.
#[cfg(feature = "cli")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod git_dep;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod host_descriptor;
mod naming;
mod native_path;
mod numeric_literal;
#[cfg(feature = "cli")]
mod output_layout;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod pass;
#[cfg(feature = "cli")]
mod path_comparison;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod path_display;
#[cfg(feature = "cli")]
mod user_paths;
// The `Pipeline` trait the two binaries' front-ends impl. Pure — it
// references only `package_collection` core types and the phase AST — so it
// stays core; the fs-coupled compile drivers that *use* it live in
// the `cli`-gated `cmd` layer.
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod backends;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod pipeline;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod pretty;
// The lexical scope walk over the Surface AST — the shared "what names
// are in scope at this byte offset?" candidate source behind LSP and
// REPL completion. Pure over the always-compiled AST, so it stays core.
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod scope_walk;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod sig;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod span;
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod tokens;
#[cfg(feature = "cli")]
mod unused_code;

// Driver / IO layer (`cli` feature). These modules carry the fs /
// process / time the pure eval core does not: `cache` reads and writes
// files and hashes with blake3; `cmd/*` calls `process::exit` /
// `env::current_dir`. A `--no-default-features --features surface`
// build (and every `wasm32-unknown-unknown` build) drops them
// entirely, leaving only the parse → typecheck → elaborate → eval
// pipeline. Gated together with `crate::run` below.
#[cfg(feature = "cli")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod cache;
#[cfg(feature = "cli")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod cmd;

// Full-surface support modules, including shared compile-time normalization
// and the source adapters that prepare its input.
#[cfg(all(feature = "surface", feature = "cli"))]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod kiodoc;
#[cfg(feature = "surface")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod normalization;
// In-memory normalization for embedding hosts. Reachable with `surface`
// alone — no `cli` / `repl` — because it feeds source into the pipeline in
// memory and never links the fs/process driver layer.
#[cfg(feature = "surface")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod normalize_source;

// Prime modules. `prime::typer`, `prime::canonical`, and the pure strict-Kio'
// lowering walk are shared: the
// full surface compiler validates and canonicalizes the `Lowered ->
// Prime` substitution output, and the kio-prime pipeline uses the same
// validator and statement-spine normalizer after `prime::lower`.
// `prime::pipeline` stays behind the `prime` feature so the kio-prime driver
// remains out of the surface-only compiler slice.
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod prime;

// The language server checks live document overlays through the
// surface pipeline. Its Cargo feature enables both `surface` and `cli`.
#[cfg(all(feature = "surface", feature = "lsp", feature = "cli"))]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod lsp;

// Shared REPL inspector core. This excludes terminal dependencies so
// browser wrappers can reuse command parsing and session state without
// reedline.
#[cfg(feature = "repl-core")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod repl_core;

// Interactive prompt over `repl_core`.
// The `repl` cargo feature implies `repl-core`, so the terminal UI and
// wasm wrapper share command/session behavior.
#[cfg(feature = "repl")]
#[doc = "Evolving compiler interface. See [API stability](crate#api-stability)."]
pub mod repl;

pub use exit_code::ExitCode;

/// Base GitHub URL used by `--help` output when linking the
/// authoritative specs. Pinned to the current release tag so the
/// links a user sees in their terminal never drift out from under
/// the `kio` binary they're running. Mirrors the repo-wide version
/// number — the repository version check extracts the
/// tag version from this constant and asserts it agrees
/// with the manifest versions across the tree.
pub const KIO_DOCS_BASE_URL: &str = "https://github.com/jdevuyst/kio/blob/releases/v0.3.6";

/// Render bundled documentation references with copyable offline and web routes.
pub fn documentation_help(template: &str) -> String {
    let mut rendered = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{base}/") {
        rendered.push_str(&rest[..start]);
        let target = &rest[start + "{base}/".len()..];
        let length = target
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || b"/_-.#".contains(byte))
            .count();
        let reference = target[..length].trim_end_matches('.');
        let path = reference.split('#').next().expect("documentation path");
        if path.starts_with("docs/")
            || path.starts_with("specs/")
            || matches!(path, "KIO-FOR-AGENTS.md" | "TERMINOLOGY.md")
        {
            rendered.push_str(&format!(
                "kio manual cat {path} ({KIO_DOCS_BASE_URL}/{reference})"
            ));
        } else {
            rendered.push_str(KIO_DOCS_BASE_URL);
            rendered.push('/');
            rendered.push_str(reference);
        }
        rest = &target[reference.len()..];
    }
    rendered.push_str(rest);
    rendered
}

#[cfg(all(test, feature = "cli"))]
#[test]
fn documentation_routes_share_targets_and_keep_fragments_web_only() {
    assert_eq!(
        documentation_help("See {base}/specs/cli.md#kio-manual."),
        format!("See kio manual cat specs/cli.md ({KIO_DOCS_BASE_URL}/specs/cli.md#kio-manual).")
    );
    assert_eq!(
        documentation_help("{base}/docs/README.md and {base}/KIO-FOR-AGENTS.md"),
        format!(
            "kio manual cat docs/README.md ({KIO_DOCS_BASE_URL}/docs/README.md) and kio manual cat KIO-FOR-AGENTS.md ({KIO_DOCS_BASE_URL}/KIO-FOR-AGENTS.md)"
        )
    );
    assert_eq!(
        documentation_help("{base}/TERMINOLOGY.md#data-shapes-and-types"),
        format!(
            "kio manual cat TERMINOLOGY.md ({KIO_DOCS_BASE_URL}/TERMINOLOGY.md#data-shapes-and-types)"
        )
    );
    assert_eq!(
        documentation_help("{base}/README.md"),
        format!("{KIO_DOCS_BASE_URL}/README.md")
    );
    let external =
        "Report at https://github.com/jdevuyst/kio/issues or https://crates.io/crates/flate2";
    assert_eq!(documentation_help(external), external);
}

#[cfg(feature = "cli")]
mod help;

/// The worker-thread stack size, in bytes, that [`run_on_worker`]
/// allocates for the compiler's recursive passes. The default is large
/// because several passes (the recursive-descent parser, structural
/// recovery, the Kio'-source pretty-printer) recurse once per level of
/// AST nesting, and a deeply nested but perfectly legal program — e.g. a
/// `match` / `if` / `do` body nested hundreds of levels deep — would
/// otherwise overflow a default ~8 MiB stack and abort the process. The
/// size is virtual address space; only touched pages cost real memory,
/// so a shallow program pays nothing. Override with
/// `KIO_STACK_SIZE_MB=<n>` (e.g. for a constrained sandbox).
#[cfg(feature = "cli")]
const DEFAULT_WORKER_STACK_BYTES: usize = 1024 * 1024 * 1024;

/// Resolve the worker / rayon stack size, honoring `KIO_STACK_SIZE_MB`.
#[cfg(feature = "cli")]
fn worker_stack_bytes() -> usize {
    std::env::var("KIO_STACK_SIZE_MB")
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|mb| *mb > 0)
        .map(|mb| mb * 1024 * 1024)
        .unwrap_or(DEFAULT_WORKER_STACK_BYTES)
}

/// Run [`run`] on a dedicated worker thread with a large stack so that
/// deeply nested (but legal) programs compile instead of overflowing the
/// default thread stack. The compiler's recursive passes are bounded by
/// the *depth* of the input's AST nesting, not by any fixed limit; the
/// only thing standing between "compiles" and "stack-overflow abort" is
/// available stack, so the binary entry points route through here.
///
/// Under the `parallel` feature this also pins rayon's global thread
/// pool to the same stack size — the per-module fan-outs (parse, recover,
/// the cache-key Kio' emit) run *inside* rayon workers, whose default
/// stack is smaller still, so the deep-nesting recursion can land there
/// too. The pool is configured once, before any fan-out spins it up.
#[cfg(feature = "cli")]
pub fn run_on_worker(args: &[String], prime_only: bool) -> ExitCode {
    let stack = worker_stack_bytes();

    #[cfg(feature = "parallel")]
    {
        // Best-effort: if the global pool was already built (it isn't,
        // this early), the error is ignored and rayon keeps its default.
        let _ = rayon::ThreadPoolBuilder::new()
            .stack_size(stack)
            .build_global();
    }

    let args: Vec<String> = args.to_vec();
    let handle = std::thread::Builder::new()
        .name("kio-main".to_owned())
        .stack_size(stack)
        .spawn(move || run(&args, prime_only))
        .expect("spawn kio worker thread");
    // A panic inside the worker propagates here; resume it so the
    // process aborts with the original message rather than swallowing it.
    match handle.join() {
        Ok(code) => code,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// The `-V` / `--version` line: `kio 0.1.0` for a release build, or
/// `kio 0.1.0-dev (a5163989)` for a build ahead of the release tag —
/// `-dirty` when the working tree has uncommitted tracked changes. The
/// provenance suffix comes from `KIO_GIT_INFO` (set by `build.rs`); it is
/// empty for a release build or a git-less build from a published crate,
/// where the bare version prints. `kio-prime` reports its own name.
#[cfg(feature = "cli")]
pub fn version_line(prime_only: bool) -> String {
    let name = if prime_only { "kio-prime" } else { "kio" };
    let base = env!("CARGO_PKG_VERSION");
    match option_env!("KIO_GIT_INFO") {
        Some(info) if !info.is_empty() => format!("{name} {base}-dev ({info})"),
        _ => format!("{name} {base}"),
    }
}

/// Top-level dispatch. `prime_only` toggles Kio'-only mode (the
/// `kio-prime` binary always sets this; the `kio` binary never does).
///
/// Gated behind `cli`: it dispatches into the driver `cmd::*` modules
/// (and `kiodoc` / `lsp` / `repl`), which a `--no-default-features
/// --features surface` build does not compile. A host embedding the pure
/// eval core uses the lib API directly instead of `run`.
#[cfg(feature = "cli")]
pub fn run(args: &[String], prime_only: bool) -> ExitCode {
    let owned_args = strip_no_cache_flags(args);
    if owned_args.len() != args.len() {
        cache::policy::disable_for_process();
    }
    let args: &[String] = &owned_args;

    let usage = || {
        let template = cmd::grammar::usage(prime_only);
        help::render(&template, prime_only, diagnostic::ColorMode::for_stderr())
    };

    let Some(first) = args.first() else {
        eprintln!("{}", usage());
        return ExitCode::Usage;
    };

    let code = match first.as_str() {
        "-h" | "--help" => {
            help::print(&cmd::grammar::usage(prime_only), prime_only);
            ExitCode::Success
        }
        "-V" | "--version" => {
            println!("{}", version_line(prime_only));
            ExitCode::Success
        }
        "init" | "setup" => {
            if prime_only {
                eprintln!("error: unknown subcommand: {first}");
                eprintln!();
                eprintln!("{}", usage());
                ExitCode::Usage
            } else if first == "setup" {
                cmd::init::setup(&args[1..])
            } else {
                cmd::init::run(&args[1..])
            }
        }
        "config" if !prime_only => cmd::config::run(&args[1..]),
        #[cfg(feature = "lsp")]
        "query" if !prime_only => cmd::query::run(&args[1..]),
        #[cfg(feature = "repl")]
        "view" if !prime_only => cmd::view::run(&args[1..]),
        "check" => cmd::check::run(&args[1..], prime_only),
        "build" => cmd::build::run(&args[1..], prime_only),
        "fmt" => cmd::fmt::run(&args[1..], prime_only),
        "cache" => cmd::cache::run_in_mode(&args[1..], prime_only),
        "clean" => cmd::clean::run(&args[1..], prime_only),
        // Dependency management is shared by both binaries, like `build` /
        // `check` / `cache`: materialization is a command-level fetch /
        // re-root / pin step that observes no surface-vs-Kio' distinction
        // (a `kio-prime` build already materializes git dependencies the
        // same way), so `kio-prime dep` runs the identical resolver.
        "dep" => cmd::dep::run_in_mode(&args[1..], prime_only),
        #[cfg(feature = "surface")]
        "test" => cmd::test::run(&args[1..], prime_only),
        "sig" => cmd::sig::run_in_mode(&args[1..], prime_only),
        #[cfg(feature = "surface")]
        "doc" => {
            if prime_only {
                eprintln!("error: unknown subcommand: doc");
                eprintln!();
                eprintln!("{}", usage());
                ExitCode::Usage
            } else {
                kiodoc::run(&args[1..])
            }
        }
        #[cfg(all(feature = "surface", feature = "lsp"))]
        "lsp" => {
            if prime_only {
                eprintln!("error: unknown subcommand: lsp");
                eprintln!();
                eprintln!("{}", usage());
                ExitCode::Usage
            } else {
                lsp::run(&args[1..])
            }
        }
        #[cfg(feature = "repl")]
        "repl" => {
            if prime_only {
                eprintln!("error: unknown subcommand: repl");
                eprintln!();
                eprintln!("{}", usage());
                ExitCode::Usage
            } else {
                repl::run(&args[1..])
            }
        }
        // Shell completions are a `kio`-only surface: the Kio'-only
        // `kio-prime` binary has its own (smaller) subcommand set, so
        // a completion script generated for it would advertise the
        // wrong grammar. Same prime-only rejection shape the other
        // kio-only subcommands use.
        "completions" => {
            if prime_only {
                eprintln!("error: unknown subcommand: completions");
                eprintln!();
                eprintln!("{}", usage());
                ExitCode::Usage
            } else {
                cmd::completions::run(&args[1..])
            }
        }
        // Internal namespace: not advertised in `usage` (same
        // convention as the `kio-prime` binary). Both the public
        // `kio` and the Kio'-only `kio-prime` route through here so
        // `kio-prime debug tokens` works on Kio'-only sources too —
        // the subcommand is a pure tokenization dump and shares no
        // state with the typer pipeline.
        "debug" => cmd::debug::run(&args[1..]),
        other => {
            eprintln!("error: unknown subcommand: {other}");
            // A near-miss against an advertised subcommand earns a
            // did-you-mean before the full usage. The candidate set
            // mirrors the dispatch arms reachable in this mode/build
            // (the prime binary advertises a smaller set); `debug`
            // stays unadvertised, so it's excluded.
            let mut candidates = cmd::grammar::names(prime_only);
            candidates.sort_unstable();
            if let Some(near) = crate::error::closest_name(other, candidates) {
                eprintln!("did you mean `{near}`?");
            }
            eprintln!();
            eprintln!("{}", usage());
            ExitCode::Usage
        }
    };
    if matches!(code, ExitCode::Success) {
        cache::gc::finish_successful_command();
    }
    code
}

#[cfg(feature = "cli")]
fn strip_no_cache_flags(args: &[String]) -> Vec<String> {
    // Command-owned option operands and build targets after `--` are
    // literal. An unconsumed `--no-cache` remains a global option.
    let command = args
        .iter()
        .find(|arg| arg.as_str() != "--no-cache")
        .map(String::as_str);
    let mut value = false;
    let mut ended = false;
    args.iter()
        .filter(|arg| {
            if value || ended {
                value = false;
                return true;
            }
            match command {
                Some("build" | "clean") => {
                    value = cmd::build::is_value_option(arg);
                    ended = arg.as_str() == "--";
                }
                Some("sig") => value = cmd::sig::is_value_option(arg),
                Some("check" | "test" | "dep") => value = arg.as_str() == "--ignore-warning",
                _ => {}
            }
            arg.as_str() != "--no-cache"
        })
        .cloned()
        .collect()
}

// These exercise `run`, so they share its `cli` gate.
#[cfg(all(test, feature = "cli"))]
mod tests {
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn named_build_no_cache_extraction_preserves_package_values_and_literal_targets() {
        assert_eq!(
            strip_no_cache_flags(&argv(&[
                "--no-cache",
                "build",
                "web",
                "--pkg",
                "--no-cache",
                "--no-cache",
                "--",
                "--no-cache"
            ])),
            argv(&["build", "web", "--pkg", "--no-cache", "--", "--no-cache"])
        );
        assert_eq!(
            strip_no_cache_flags(&argv(&[
                "build",
                "--package=--no-cache",
                "web",
                "--no-cache"
            ])),
            argv(&["build", "--package=--no-cache", "web"])
        );
        assert_eq!(
            strip_no_cache_flags(&argv(&["check", "--", "--no-cache"])),
            argv(&["check", "--"]),
            "other commands retain their existing global-option handling"
        );
    }

    /// Empty argv prints usage and returns `Usage` exit. Both modes
    /// share the same shape.
    #[test]
    fn empty_argv_returns_usage_exit() {
        assert_eq!(run(&[], false), ExitCode::Usage);
        assert_eq!(run(&[], true), ExitCode::Usage);
    }

    /// `-h` / `--help` short-circuit before subcommand dispatch and
    /// return `Success` — even with no other args.
    #[test]
    fn help_flag_returns_success() {
        assert_eq!(run(&argv(&["-h"]), false), ExitCode::Success);
        assert_eq!(run(&argv(&["--help"]), false), ExitCode::Success);
        assert_eq!(run(&argv(&["-h"]), true), ExitCode::Success);
        assert_eq!(run(&argv(&["--help"]), true), ExitCode::Success);
    }

    /// `-V` / `--version` short-circuit before subcommand dispatch and
    /// return `Success`, in both binaries.
    #[test]
    fn version_flag_returns_success() {
        assert_eq!(run(&argv(&["-V"]), false), ExitCode::Success);
        assert_eq!(run(&argv(&["--version"]), false), ExitCode::Success);
        assert_eq!(run(&argv(&["-V"]), true), ExitCode::Success);
        assert_eq!(run(&argv(&["--version"]), true), ExitCode::Success);
    }

    /// The version line names the binary and carries the crate version.
    #[test]
    fn version_line_names_binary_and_version() {
        let kio = version_line(false);
        assert!(kio.starts_with("kio "), "unexpected: {kio}");
        assert!(kio.contains(env!("CARGO_PKG_VERSION")), "unexpected: {kio}");

        let prime = version_line(true);
        assert!(prime.starts_with("kio-prime "), "unexpected: {prime}");
        assert!(
            prime.contains(env!("CARGO_PKG_VERSION")),
            "unexpected: {prime}"
        );
    }

    /// An unknown subcommand prints "error: unknown subcommand"
    /// followed by usage, and returns `Usage`. Mode-independent.
    #[test]
    fn unknown_subcommand_returns_usage_exit() {
        assert_eq!(run(&argv(&["nonexistent"]), false), ExitCode::Usage);
        assert_eq!(run(&argv(&["nonexistent"]), true), ExitCode::Usage);
    }

    /// `kio-prime` mode rejects `test` as an unknown subcommand
    /// (the kio-prime binary's slice excludes the test driver). The
    /// kio binary, on the other hand, accepts `test` and routes
    /// through `cmd::test::run`. Smoke-checks the cfg-gated dispatch
    /// without exercising the test driver itself.
    #[cfg(feature = "surface")]
    #[test]
    fn prime_only_mode_rejects_test_subcommand() {
        // No package on disk to test, so the full-mode call would
        // exit with whatever `cmd::test::run` returns for an empty
        // cwd — we don't assert on that. We only assert that the
        // prime-only path takes the "unknown subcommand" branch.
        assert_eq!(run(&argv(&["test"]), true), ExitCode::Usage);
    }
}
