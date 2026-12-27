//! Terminal prompt for working in scratch and in modules from disk.
//!
//! Both interactive and piped commands recheck changed sources before
//! dispatch. Expressions use the compiler's host-independent evaluator.
//!
//! ## Shared Core
//!
//! - [`crate::repl_core::session`] — the loaded-module set, the current pointer, and
//!   the cached whole-package analysis.
//! - [`crate::repl_core::commands`] — meta-command parsing, the synonym table, and the
//!   per-command handlers.
//! - [`crate::repl_core::expr_query`] — the expression-query entry point:
//!   wraps a queried expression in a synthetic function, type-checks
//!   it through an overlay, and returns the typed `Prime` AST.
//! - [`crate::repl_core::highlight`] — Kio-aware ANSI highlighting of
//!   REPL output.
//!
//! ## Terminal Submodules
//!
//! - [`completion`] — the reedline [`Completer`](reedline::Completer)
//!   / [`Highlighter`](reedline::Highlighter) /
//!   [`Hinter`](reedline::Hinter) / [`Validator`](reedline::Validator)
//!   driving tab completion and live input highlighting.
//! - [`prompt`] — the reedline [`Prompt`](reedline::Prompt) rendering
//!   the module-aware `kio[<module>]> ` prompt.
//!
//! ## Loop
//!
//! 1. Read the current directory; the REPL runs on its module tree
//!    regardless of whether a `*.pkg.kio` package file is present.
//! 2. Branch on whether stdin is a terminal. An **interactive** stdin
//!    opens reedline with the completer / highlighter / hinter /
//!    validator installed and history loaded; a **piped** stdin (a
//!    transcript fed over a pipe — smoke tests, CI harnesses, agents
//!    driving the REPL) reads lines with `BufRead` directly, since
//!    reedline unconditionally tries to put the terminal in raw mode
//!    and errors on a pipe.
//! 3. Check for changes to the saved program before answering the command.
//! 4. Parse the line into a [`commands::Command`] and run it. Both
//!    branches share the [`dispatch_line`] helper so they cannot
//!    drift.
//! 5. Loop until `:quit`, Ctrl-D, or EOF.

pub mod completion;
mod menu;
mod preview;
pub mod prompt;

use std::io::{BufRead, IsTerminal};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use reedline::{
    Emacs, FileBackedHistory, KeyCode, KeyModifiers, Reedline, ReedlineEvent, ReedlineMenu, Signal,
    default_emacs_keybindings,
};

use crate::ExitCode;

use crate::repl_core::Prompt;
use crate::repl_core::commands::{Command, parse_command};
use crate::repl_core::highlight::Palette;
use crate::repl_core::session::Session;
use completion::{NameSet, ReplCompleter, ReplHighlighter, ReplHinter, ReplValidator};
use menu::completion_menu;
use prompt::{CurrentModule, KioPrompt};

/// The capacity (max entries) of the file-backed REPL history, the
/// reedline analogue of rustyline's default history length.
const HISTORY_CAPACITY: usize = 1000;

/// The name the completion menu is registered under. The `Tab`
/// keybinding triggers the menu by this name (reedline matches the
/// `ReedlineEvent::Menu` name against the registered menu), so the two
/// must agree.
const COMPLETION_MENU_NAME: &str = "completion_menu";

/// The emacs keybindings the REPL runs under: reedline's defaults plus
/// Ctrl-J for a literal newline and a `Tab` binding for completion
/// (which cycles to the next candidate once it is open).
///
/// reedline's default emacs map supplies `Enter` to accept the highlighted
/// candidate and `Esc` to dismiss the menu. `Tab` is unbound by default.
fn menu_keybindings() -> reedline::Keybindings {
    let mut keybindings = default_emacs_keybindings();
    // The default Shift-Enter binding inserts a newline. Ctrl-J works
    // even in terminals that send plain Enter for Shift-Enter.
    keybindings.add_binding(
        KeyModifiers::CONTROL,
        KeyCode::Char('j'),
        ReedlineEvent::Edit(vec![reedline::EditCommand::InsertNewline]),
    );
    keybindings.add_binding(
        KeyModifiers::NONE,
        KeyCode::Tab,
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::Menu(COMPLETION_MENU_NAME.to_owned()),
            ReedlineEvent::MenuNext,
        ]),
    );
    keybindings
}

const HELP_TEMPLATE: &str = "Usage: kio repl [--linger[=DURATION]] [<selector>...]

Use --linger to share saved-file analysis with kio check. An explicit
duration such as --linger=5m changes the idle timeout. The prompt keeps
its own scratch definitions. See {base}/docs/guides/settings.md.

Try expressions, define functions and inspect modules in the current
directory. No package file or host implementation is required.

Start in scratch or give a module path such as op/main to inspect that
module. You can also use a filename or file stem. With several selectors,
the last selected module supplies the current scope.

Use `:ls op/main` to browse a module, `:enter op/main` to try expressions
in its scope, and `:leave` to return to scratch. Type `:help` for more
commands. Saved changes are checked before the next command.

Options:
  -h, --help    Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on clean exit (`:quit`
or end-of-input); 1 (internal error) when the interactive terminal
could not be opened or the current directory could not be read; 2 on
CLI usage error (unknown flag, or a startup selector that matches no
module).

See {base}/specs/cli.md#kio-repl-selector for the documented surface.";

/// The current module of `session` as the [`CurrentModule`] cell
/// carries it: the slash path when a module is current, `None`
/// otherwise.
///
/// reedline owns the [`KioPrompt`], so the prompt cannot read the
/// session directly each turn the way the rustyline-era
/// `render_prompt(&Session)` did. Instead the loop refreshes the
/// shared cell (via [`refresh_session_state`]) after every
/// state-changing command, and [`KioPrompt`] reads the cell. This
/// helper is the one place the session's notion of "current" becomes
/// the cell's value, so the bracketed `kio[<module>]> ` shape stays
/// identical.
fn current_module_of(session: &Session) -> Option<String> {
    session.current().map(str::to_owned)
}

fn report_error(message: &str) {
    let palette = Palette::from_mode(crate::diagnostic::ColorMode::for_stderr());
    eprintln!(
        "{}",
        crate::repl_core::commands::command_error(message, palette)
    );
}

/// Entry point for `kio repl`.
///
/// Parses flags and runs the interactive loop on the current
/// directory's module tree (a `*.pkg.kio` package file is optional;
/// modules load by their FQN with no package gate). Returns
/// [`ExitCode::Success`] on a clean exit (`:quit` or EOF),
/// [`ExitCode::Usage`] for a bad invocation (unknown flag, or a startup
/// selector that matches no module), and [`ExitCode::Internal`] when
/// the terminal or current directory cannot be read.
pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        crate::help::print(HELP_TEMPLATE, false);
        return ExitCode::Success;
    }
    let (linger, args) = match crate::cmd::linger::Linger::extract(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let mut selectors: Vec<String> = Vec::new();
    for a in args {
        if let Some(flag) = a.strip_prefix('-') {
            eprintln!("error: `kio repl` does not accept the option `-{flag}`");
            return ExitCode::Usage;
        }
        selectors.push(a.clone());
    }

    let cwd = match std::env::current_dir() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: cannot read current directory: {e}");
            return ExitCode::Internal;
        }
    };

    run_loop(cwd, &selectors, linger)
}

/// The REPL loop.
///
/// Shared startup (palette, session, name set, current-module cell,
/// initial load, banner) runs once; then the loop branches on
/// whether stdin is a terminal. An **interactive** stdin gets the full
/// reedline line editor; a **piped** stdin (a transcript over a pipe —
/// smoke tests, CI harnesses, agents driving the prompt) reads with
/// `BufRead`, because reedline unconditionally puts the terminal in
/// raw mode and errors on a pipe. The two paths share
/// [`dispatch_line`], so they cannot drift.
fn run_loop(
    package_root: PathBuf,
    selectors: &[String],
    linger: Option<crate::cmd::linger::Linger>,
) -> ExitCode {
    let palette = Palette::detect();
    let mut session = Session::new(package_root.clone());

    // The shared completion name set — the completer reads it, the loop
    // refreshes it after each state-changing command.
    let name_set = Arc::new(Mutex::new(NameSet::default()));
    // The shared current-module cell — the reedline `KioPrompt` reads
    // it, the loop refreshes it (alongside the name set) after each
    // state-changing command.
    let current_module: CurrentModule = Arc::new(Mutex::new(None));

    // Bring up the package analysis so we can resolve selectors (and
    // know what to print on the banner) before the prompt opens. A
    // selector-mismatch fails fast at the usage code (the user
    // explicitly asked for a module that isn't there); a type-check
    // failure leaves the REPL interactive so the user can fix the
    // problem and `:enter` manually.
    let first = match linger.map(|option| option.start(&package_root)).transpose() {
        Ok(request) => request,
        Err(code) => return code,
    };
    session.linger = linger.map(|option| option.rejoin());
    let banner_loaded = match initial_load(&mut session, selectors, first) {
        Ok(loaded) => Some(loaded),
        Err(InitialLoadError::SelectorMismatch(msg)) => {
            eprintln!("error: {msg}");
            return ExitCode::Usage;
        }
        Err(InitialLoadError::PackageBroken(msg)) => {
            eprintln!("{msg}");
            None
        }
    };
    // The available-module set the banner advertises — every module the
    // directory's analysis discovered, whether loaded or not. Empty when
    // the analysis failed or the directory has no modules.
    let available = session.package_module_paths();
    print_banner(banner_loaded.as_deref(), &available);
    if banner_loaded.is_some() {
        refresh_session_state(&session, &Prompt::default(), &name_set, &current_module);
    }

    if std::io::stdin().is_terminal() {
        run_loop_interactive(session, palette, name_set, current_module)
    } else {
        run_loop_piped(session, palette, name_set, current_module)
    }
}

/// The interactive (terminal-stdin) loop: a reedline line editor with
/// the completer / highlighter / hinter / validator installed, history
/// persisted to the local user data directory, and the `Signal` match driving
/// Ctrl-C / Ctrl-D.
fn run_loop_interactive(
    mut session: Session,
    palette: Palette,
    name_set: Arc<Mutex<NameSet>>,
    current_module: CurrentModule,
) -> ExitCode {
    let mut prompt = Prompt::default();
    // File-backed history persists across sessions. A construction
    // failure (no writable history dir) is non-fatal — fall back to an
    // in-memory editor so the REPL still opens. The history file format
    // is reedline's, not rustyline's: an old rustyline history file at
    // the same path is overwritten, not read.
    let mut line_editor = match crate::user_paths::history()
        .and_then(|path| FileBackedHistory::with_file(HISTORY_CAPACITY, path).ok())
    {
        Some(history) => Reedline::create().with_history(Box::new(history)),
        None => Reedline::create(),
    };
    let completion_menu = Box::new(completion_menu());

    let preview = preview::Preview::start(line_editor.repaint_signal(), palette);
    line_editor = line_editor
        .use_kitty_keyboard_enhancement(true)
        .with_ansi_colors(palette != Palette::Plain)
        .with_completer(Box::new(ReplCompleter::new(Arc::clone(&name_set))))
        .with_partial_completions(true)
        .with_menu(ReedlineMenu::EngineCompleter(completion_menu))
        .with_edit_mode(Box::new(Emacs::new(menu_keybindings())))
        .with_highlighter(Box::new(ReplHighlighter::new(
            palette,
            Arc::clone(&name_set),
        )))
        .with_hinter(Box::new(ReplHinter::new(Arc::clone(&name_set))))
        .with_validator(Box::new(ReplValidator));

    if let Some(status) = preview.clone() {
        line_editor = line_editor.with_status_line(Box::new(status));
    }
    let kio_prompt = KioPrompt::new(Arc::clone(&current_module), palette);

    loop {
        if let Some(status) = &preview {
            status.begin(prompt.preview_scope(&session));
        }
        let signal = line_editor.read_line(&kio_prompt);
        if let Some(status) = &preview {
            status.begin(None);
        }
        match signal {
            Ok(Signal::Success(line)) => {
                let keep_running = dispatch_line(
                    &mut session,
                    &mut prompt,
                    palette,
                    &name_set,
                    &current_module,
                    &line,
                );
                if !keep_running {
                    break;
                }
            }
            // Ctrl-C — abandon the current line, keep the session.
            Ok(Signal::CtrlC(_)) => continue,
            // Ctrl-D — leave the REPL.
            Ok(Signal::CtrlD) => break,
            // Other signals (host command, external break) aren't
            // wired this session; treat them as a no-op continuation.
            Ok(_) => continue,
            Err(e) => {
                eprintln!("error: line reader failed: {e}");
                break;
            }
        }
    }

    // reedline's `FileBackedHistory` persists entries as they are
    // submitted, so there is no explicit save on the way out.
    println!("bye");
    ExitCode::Success
}

/// The piped (non-terminal-stdin) loop: read lines with `BufRead`,
/// **gather continuation lines** the same way the interactive
/// validator does, and dispatch each completed input through the shared
/// [`dispatch_line`] helper. No reedline construction, no `Prompt`, no
/// highlighting, no history — a piped transcript has no terminal to
/// raw-mode and no useful history to persist. EOF (stdin close) breaks
/// the loop, the same as `Signal::CtrlD`; Ctrl-C is the parent
/// process's job.
///
/// ## Multi-line gathering
///
/// The interactive path lets reedline's [`ReplValidator`] decide when a
/// buffer is complete (an unclosed bracket / open string literal keeps
/// the buffer open across `Enter` presses). A pipe has no validator —
/// `BufRead` hands over one physical line at a time — so this loop
/// reconstructs the same behaviour explicitly: it accumulates physical
/// lines (joined with `\n`) until [`completion::input_is_complete`]
/// reports the gathered buffer is complete, then dispatches the whole
/// buffer in one go. The two paths therefore agree on what a single
/// "input" is — a transcript driving `:normalize if(true) {` across two lines
/// normalizes one expression, exactly as a user typing it interactively
/// would. EOF flushes any partial buffer so an unterminated final input
/// still reaches the parser (which surfaces the error) rather than being
/// silently dropped.
///
/// The prompt is **not** printed to stdout: the rustyline-era REPL
/// didn't print one over a pipe either (the prompt goes to the
/// terminal control stream, which is absent), and the smoke tests
/// assert on prompt-free output.
fn run_loop_piped(
    mut session: Session,
    palette: Palette,
    name_set: Arc<Mutex<NameSet>>,
    current_module: CurrentModule,
) -> ExitCode {
    let mut prompt = Prompt::default();
    let stdin = std::io::stdin();
    let mut handle = stdin.lock();
    // The gathered input: physical lines joined with `\n`, accumulated
    // until `input_is_complete` reports the buffer is complete.
    let mut gathered = String::new();
    let mut line = String::new();
    loop {
        line.clear();
        match handle.read_line(&mut line) {
            // EOF — stdin closed. Flush any partial gathered buffer so an
            // unterminated final input still reaches the parser, then
            // leave the REPL.
            Ok(0) => {
                if !gathered.trim().is_empty() {
                    dispatch_line(
                        &mut session,
                        &mut prompt,
                        palette,
                        &name_set,
                        &current_module,
                        &gathered,
                    );
                }
                break;
            }
            Ok(_) => {
                // Append the physical line (its trailing `\n` included,
                // so the lexer sees the same byte sequence the
                // interactive buffer would carry). `read_line` keeps the
                // newline; the last line before EOF may lack one, which
                // is fine — it's still a line boundary.
                gathered.push_str(&line);

                // A still-incomplete buffer keeps gathering: the
                // continuation lines belong to the same input. The empty
                // buffer (only blank lines so far) is "complete" and
                // dispatches as the no-op `dispatch_line` already treats
                // it, so blank lines never wedge the loop open.
                if !crate::repl_core::expr_query::input_is_complete(&gathered) {
                    continue;
                }

                let input = std::mem::take(&mut gathered);
                let keep_running = dispatch_line(
                    &mut session,
                    &mut prompt,
                    palette,
                    &name_set,
                    &current_module,
                    &input,
                );
                if !keep_running {
                    break;
                }
            }
            Err(e) => {
                eprintln!("error: reading stdin failed: {e}");
                break;
            }
        }
    }

    println!("bye");
    ExitCode::Success
}

/// Process one input line — the shared body of both loops.
///
/// Trims the line, checks for saved changes, parses and runs the
/// command, prints its output, and refreshes the session state after a
/// state-changing command. Returns whether the loop should keep
/// running (`false` after `:quit`). An empty line is a no-op that keeps
/// the loop running.
///
/// Factoring this out is what keeps the interactive and piped loops
/// from drifting: both read a line by their own means, then hand it
/// here for identical handling.
fn dispatch_line(
    session: &mut Session,
    prompt: &mut Prompt,
    palette: Palette,
    name_set: &Arc<Mutex<NameSet>>,
    current_module: &CurrentModule,
    line: &str,
) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return true;
    }

    let changed = session.detect_source_changes();
    if !changed.is_empty() {
        handle_auto_reload(session, prompt, &changed);
        refresh_session_state(session, prompt, name_set, current_module);
    }

    match parse_command(trimmed) {
        Ok(cmd) => {
            let state_changing = is_state_changing(&cmd);
            let outcome = cmd.run(session, prompt, palette);
            if let Some(target) = outcome.view
                && let Err(err) = crate::cmd::view::from_prompt(prompt.scope(session), target)
            {
                report_error(&format!("cannot display source: {err}"));
            }
            if !outcome.output.is_empty() {
                println!("{}", outcome.output);
            }
            if !outcome.keep_running {
                return false;
            }
            if state_changing {
                refresh_session_state(session, prompt, name_set, current_module);
            }
        }
        Err(e) => {
            report_error(&e.0);
        }
    }
    true
}

/// Whether a command changes session state in a way that affects the
/// completion name set or the current module (`:enter` / `:leave` /
/// `:reset`).
fn is_state_changing(cmd: &Command) -> bool {
    matches!(
        cmd,
        Command::Enter(_)
            | Command::Leave
            | Command::Reset
            | Command::Expr(_)
            | Command::Undef { .. }
    )
}

/// Refresh the shared session state the line editor reads: the
/// completion [`NameSet`] and the [`CurrentModule`] cell the reedline
/// [`KioPrompt`] renders. Called after each state-changing command so
/// the next completion request and the next prompt render reflect the
/// session. The name set itself is built by the terminal-free
/// [`NameSet::from_session`] the browser wrapper also uses.
fn refresh_session_state(
    session: &Session,
    prompt: &Prompt,
    name_set: &Arc<Mutex<NameSet>>,
    current_module: &CurrentModule,
) {
    // Update the current-module cell the prompt reads.
    *current_module
        .lock()
        .expect("current-module mutex not poisoned") = current_module_of(session);

    *name_set.lock().expect("name-set mutex not poisoned") =
        NameSet::from_session(prompt.scope(session));
}

/// Publish the new program only after checking all its sources together.
fn handle_auto_reload(
    session: &mut Session,
    prompt: &mut Prompt,
    changed: &std::collections::BTreeSet<String>,
) {
    let visiting = current_module_of(session);
    match session.refresh() {
        Ok(()) => {
            let joined: Vec<String> = changed.iter().cloned().collect();
            println!("reloaded {}", joined.join(", "));
            if let Some(module) = visiting
                && session.module(&module).is_none()
            {
                session.leave();
                println!("module `{module}` is gone. Back in scratch");
            }
            let palette = Palette::from_mode(crate::diagnostic::ColorMode::for_stderr());
            for notice in prompt.recheck(session) {
                eprintln!(
                    "{}",
                    crate::repl_core::commands::present_error(notice, palette)
                );
            }
        }
        Err(failure) => {
            if session.analysis().is_some() {
                eprintln!("reload failed — keeping the previous version:");
            } else {
                eprintln!("reload failed:");
            }
            crate::cmd::check::report_analysis_failure(&failure);
        }
    }
}

/// Print the one-time opening banner.
///
/// The REPL opens on a blank slate: nothing is loaded at startup
/// unless the user passed a startup `<selector>`. `loaded` lists the
/// slash paths of every module a startup selector brought into the
/// session, in load order — empty on a no-selector launch, `None` when
/// the initial analysis failed (the error was already printed).
/// `available` is every module the directory's analysis discovered
/// (loaded or not); the banner reports its count and how to bring one
/// in, so the user knows what is there to `:enter`.
fn print_banner(loaded: Option<&[String]>, available: &[String]) {
    println!("kio repl — interactive Kio");
    let color = crate::diagnostic::ColorMode::for_stdout();
    match loaded {
        // A startup selector loaded a subset — name them.
        Some(modules) if !modules.is_empty() => {
            println!("loaded: {}", modules.join(", "));
        }
        // Blank-slate launch (or a failed analysis): nothing loaded.
        // Advertise what the directory has and how to bring it in.
        _ => {
            if available.is_empty() {
                println!("(no modules in this directory)");
            } else {
                let count = available.len();
                let noun = if count == 1 { "module" } else { "modules" };
                println!(
                    "{count} {noun} available — {} to inspect a module ({} lists its declarations)",
                    crate::diagnostic::style_inline_code("`:enter <module>`", color),
                    crate::diagnostic::style_inline_code("`:ls <module>`", color)
                );
            }
        }
    }
    println!(
        "type {} for commands, {} to leave",
        crate::diagnostic::style_inline_code("`:help`", color),
        crate::diagnostic::style_inline_code("`:quit`", color)
    );
}

/// Resolve a list of startup selectors against the directory's
/// modules and load them into `session`.
///
/// **Blank-slate startup.** With no selectors, nothing is loaded —
/// the REPL opens empty and the user brings modules in with `:enter`.
/// With one or more selectors, each must match a module: matching is
/// by the module's slash path (`op/main`), by the filename of the
/// module's `.kio` file (with or without the `.kio` extension), or by
/// the file's stem (the filename minus `.kio`).
///
/// Returns the slash paths of every module that ended up loaded, in
/// load order (empty when no selectors were given). Errors
/// string-format the failure: the directory's modules don't
/// type-check, or one of the selectors didn't match any module. On
/// failure the session may already have loaded some modules (the
/// partial state is left in place so the user can inspect it).
fn initial_load(
    session: &mut Session,
    selectors: &[String],
    first: Option<crate::cmd::linger::Request>,
) -> Result<Vec<String>, InitialLoadError> {
    // Refresh first — this analyses the directory's modules and
    // populates the available-module list (the banner reads it, and
    // selector resolution needs it). A type error leaves the REPL
    // interactive (the user can fix the source and `:enter` after), but
    // skip the auto-load: it would just print the same error N times.
    if let Err(failure) = session.refresh_with(first.as_ref()) {
        return Err(InitialLoadError::PackageBroken(format!(
            "the directory's modules do not type-check — open the REPL with no loads:\n{}",
            crate::repl_core::commands::render_failure(
                &failure,
                crate::diagnostic::ColorMode::for_stderr(),
            )
        )));
    }

    // Blank slate: with no selectors, load nothing. The user brings
    // modules in with `:enter`.
    if selectors.is_empty() {
        return Ok(Vec::new());
    }

    let available = session.package_module_paths();
    let targets: Vec<String> = {
        let mut chosen: Vec<String> = Vec::new();
        for sel in selectors {
            match resolve_selector(session, sel, &available) {
                Some(module_path) => {
                    if !chosen.contains(&module_path) {
                        chosen.push(module_path);
                    }
                }
                None => {
                    return Err(InitialLoadError::SelectorMismatch(format!(
                        "selector `{sel}` matches no regular module — \
                         available: {}",
                        if available.is_empty() {
                            "(none)".to_owned()
                        } else {
                            available
                                .iter()
                                .map(String::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        }
                    )));
                }
            }
        }
        chosen
    };

    let palette = Palette::plain();
    let mut loaded: Vec<String> = Vec::new();
    for module_path in &targets {
        // `cmd_enter` returns a status string we don't display at
        // startup — the banner enumerates the result, so a per-module
        // "loaded X" line would be noise. We still need its planning
        // to run, so call it for the side effect.
        let _ = crate::repl_core::commands::cmd_enter_for_startup(session, module_path, palette);
        if session.module(module_path).is_some() {
            loaded.push(module_path.clone());
        }
    }
    Ok(loaded)
}

/// Why the startup auto-load could not complete.
enum InitialLoadError {
    /// A `<selector>` argument matched no regular module. The user
    /// asked for something that isn't there; treat it like any other
    /// usage error and exit non-zero.
    SelectorMismatch(String),
    /// The package itself does not type-check. The REPL still opens
    /// (the user may want to inspect after a fix) but with nothing
    /// loaded.
    PackageBroken(String),
}

/// Match one startup selector against the regular-module set.
/// Returns the matching module's slash path or `None` if no regular
/// module matches.
fn resolve_selector(session: &Session, selector: &str, available: &[String]) -> Option<String> {
    // (a) The selector is the module path of a regular module.
    if available.iter().any(|module_path| module_path == selector) {
        return Some(selector.to_owned());
    }
    // (b) The selector matches a regular module's filename — with or
    // without the `.kio` extension.
    let stem = selector.strip_suffix(".kio").unwrap_or(selector);
    for module_path in available {
        let Some(file_path) = session.module_file(module_path) else {
            continue;
        };
        let file_name = file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let file_stem = file_path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if file_name == selector || file_stem == stem {
            return Some(module_path.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repl_core::session::StagedModule;

    #[test]
    fn explicit_newlines_bypass_submission_and_plain_enter_still_submits() {
        use reedline::EditCommand;
        let keys = menu_keybindings();
        for (modifier, key) in [
            (KeyModifiers::CONTROL, KeyCode::Char('j')),
            (KeyModifiers::SHIFT, KeyCode::Enter),
        ] {
            assert_eq!(
                keys.find_binding(modifier, key),
                Some(ReedlineEvent::Edit(vec![EditCommand::InsertNewline]))
            );
        }
        assert_eq!(
            keys.find_binding(KeyModifiers::NONE, KeyCode::Enter),
            Some(ReedlineEvent::Enter)
        );
    }

    #[test]
    fn completion_menu_passes_the_full_line_and_absolute_cursor() {
        #[derive(Default)]
        struct RecordingCompleter(Vec<(String, usize)>);
        impl reedline::Completer for RecordingCompleter {
            fn complete(&mut self, line: &str, cursor: usize) -> reedline::CompletionResult {
                self.0.push((line.to_owned(), cursor));
                reedline::CompletionResult::fresh(Vec::new())
            }
        }
        let mut editor = reedline::Editor::default();
        let mut menu = completion_menu();
        let mut completer = RecordingCompleter::default();
        for line in [":source item_", ":source item_39"] {
            editor.edit_buffer(
                |buffer| buffer.set_buffer(line.to_owned()),
                reedline::UndoBehavior::CreateUndoPoint,
            );
            reedline::Menu::update_values(&mut menu, &mut editor, &mut completer);
        }
        assert_eq!(
            completer.0,
            vec![
                (":source item_".to_owned(), 13),
                (":source item_39".to_owned(), 15)
            ]
        );
    }

    #[test]
    fn is_state_changing_classifies_commands() {
        assert!(is_state_changing(&Command::Enter("x".to_owned())));
        assert!(is_state_changing(&Command::Leave));
        assert!(is_state_changing(&Command::Reset));
        // Query commands do not change the name set.
        assert!(!is_state_changing(&Command::Mods));
        assert!(!is_state_changing(&Command::Type("x".to_owned())));
        assert!(!is_state_changing(&Command::Help));
    }

    /// The two-line `<context>\nkio> ` shape the reedline `KioPrompt`
    /// renders for a given current-module cell value, under the plain
    /// palette (no escapes) so the assertions match literal text — the
    /// post-reedline analogue of the rustyline-era
    /// `render_prompt(&Session)` shape assertions. The full styled /
    /// truncation behaviour is pinned in `prompt.rs`'s own tests.
    fn rendered_prompt(current: Option<&str>) -> String {
        use reedline::Prompt;
        let cell: CurrentModule = Arc::new(Mutex::new(current.map(str::to_owned)));
        KioPrompt::new(cell, Palette::plain())
            .render_prompt_left()
            .into_owned()
    }

    #[test]
    fn current_module_of_is_none_for_fresh_session() {
        let session = Session::new(PathBuf::from("/tmp/pkg"));
        assert_eq!(current_module_of(&session), None);
        assert_eq!(rendered_prompt(None), "kio> ");
    }

    #[test]
    fn current_module_of_names_the_loaded_module() {
        // Stage a module and set it current via `commit_load`; the cell
        // then carries the slash module path, and
        // the prompt names it on the context line above the `kio> `
        // symbol.
        let mut session = Session::new(PathBuf::from("/tmp/pkg"));
        let module = crate::pass::parser::parse("mod pkg/demo;\npub fn run() -> . { () }\n")
            .expect("test module parses");
        let staged = StagedModule {
            path: "pkg/demo".to_owned(),
            file_path: PathBuf::from("/tmp/pkg/demo.kio"),
            module,
        };
        session.commit_load("pkg/demo", &[staged]);
        assert_eq!(current_module_of(&session), Some("pkg/demo".to_owned()));
        let prompt = rendered_prompt(Some("pkg/demo"));
        assert_eq!(prompt, "pkg/demo\nkio> ");
    }
}
