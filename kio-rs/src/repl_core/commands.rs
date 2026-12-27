//! The terminal and browser share `parse_command` and `Command::run`.
//! A leading colon takes priority over expressions. Other lines can
//! introduce an import, a declaration or a binding before the query
//! parser considers a name or expression.
//!
//! ## Bare input
//!
//! A prompt binding by itself displays its type and normal form.
//! Other queries can match more than one category.
//!
//! - A bare *name* — a single identifier, a dotted path, a
//!   fully-qualified `mod/path.item`, an operator symbol — routes to
//!   `:doc` (its doc-comment + signature, or a module summary).
//! - A bare *compound expression* — a literal, an application, an
//!   operator expression — routes to `:normalize` (its residual normal
//!   form).
//!
//! The default action runs, then a dim footer lists every command
//! applicable to the matched kind(s). Input that matches **no** kind
//! prints invalid-input guidance and the retained syntax cause. The explicit
//! `:normalize <expr>` forces reduction (useful on a name, which a
//! bare line would route to `:doc`). `:t <name-or-expression>` and
//! `:pure <name-or-expression>` accept either input category and print
//! its type or purity verdict, respectively.
//!
//! ## Synonyms
//!
//! Several commands have a short and a long spelling, both first-class
//! (and `:help` carries two short forms — `:h` and `:?`). The
//! [`canonical_name`] table maps every spelling to the canonical one.
//! Tab completion offers them all.
//!
//! ## Name resolution
//!
//! A name argument to `:t` / `:pure` / `:signature` / `:doc` / `:source`
//! / `:which` / `:refs` is resolved through the **current scope**: the
//! items the current module declares and the names it selectively imports.
//! An alias-qualified value path belongs to the expression category instead.
//! `:scope` enumerates both forms. A fully-qualified `X/a/b.name` resolves
//! directly. With no current module (right after `kio repl` opens, or after
//! `:reset`) only FQNs resolve.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::ast::{FnDef, ImportItem, ImportKind, Item, Module, Surface};
use crate::codes::ProblemCode;

use super::expr_query::{
    ExprQueryError, ExprQueryResult, InputKind, PromptSyntaxError, ReplExprQueryError,
    classify_input, classify_input_for_repl, query_expr_for_repl, query_expr_purity_for_repl,
};
use super::highlight::{Palette, highlight, highlight_type};
use super::session::Session;
#[cfg(test)]
use super::session::StagedModule;

/// A prompt command or an input awaiting classification in its scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `:enter <module-path>`
    Enter(String),
    /// `:t <name-or-expression>` — a name's type, or an arbitrary
    /// expression's synthesized type.
    Type(String),
    /// `:pure <name-or-expression>` — whether a function declaration or
    /// expression is admitted by the compiler's pure-function rule.
    Pure(String),
    /// `:signature <name>` — a named item's declaration header.
    Signature(String),
    /// `:normalize <expression>` — an expression's residual normal form.
    Normalize(String),
    /// `:doc <name>`
    Doc(String),
    /// `:source <name>`
    Source(String),
    /// Ask the terminal to open the checked source at a declaration.
    #[cfg(feature = "repl")]
    View(String),
    /// `:ls [-v] [<module-path>]` — with an argument, the named module;
    /// with none, the current module. `verbose` (`-v`) requests full
    /// signatures for declaration kinds that have them.
    Ls {
        module: Option<String>,
        verbose: bool,
    },
    /// `:mods`
    Mods,
    /// `:packages [<package-name>]` — with no argument, list the
    /// `*.pkg.kio` package files in the directory tree; with a package
    /// name (a `.pkg.kio` stem), view that package's contract.
    Packages(Option<String>),
    /// `:leave`
    Leave,
    /// `:undef [-r] <name>` removes a scratch declaration.
    Undef { name: String, recursive: bool },
    /// `:which <name>`
    Which(String),
    /// `:refs <name>`
    Refs(String),
    /// `:scope [-v]` — list everything in the current scope. `verbose`
    /// (`-v`) requests full signatures for declaration kinds that have them.
    Scope { verbose: bool },
    /// A bare (non-`:`) input query — a name (kind-aware
    /// shortcut) or a compound expression (queried in place).
    Expr(String),
    /// `:help`
    Help,
    /// `:quit`
    Quit,
    /// `:reset`
    Reset,
}

/// The outcome of running a [`Command`]: text to print plus whether
/// the session should keep running.
#[derive(Debug)]
pub struct Outcome {
    /// Text to print to the user. May be empty.
    pub output: String,
    /// `false` only for `:quit` — the REPL loop exits.
    pub keep_running: bool,
    #[cfg(feature = "repl")]
    pub(crate) view: Option<ViewTarget>,
}

impl Outcome {
    fn say(output: String) -> Self {
        Self {
            output,
            keep_running: true,
            #[cfg(feature = "repl")]
            view: None,
        }
    }

    fn quit() -> Self {
        Self {
            output: String::new(),
            keep_running: false,
            #[cfg(feature = "repl")]
            view: None,
        }
    }
}

/// An error parsing a REPL line into a [`Command`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

/// Every canonical command name, in the order `:help` lists them.
/// The session controls come last.
pub const CANONICAL_COMMANDS: &[&str] = &[
    "enter",
    "signature",
    "source",
    #[cfg(feature = "repl")]
    "view",
    "t",
    "pure",
    "normalize",
    "doc",
    "ls",
    "mods",
    "packages",
    "scope",
    "leave",
    "undef",
    "which",
    "refs",
    "help",
    "quit",
    "reset",
];

/// One `:help` row, and the single source of truth for a command's
/// one-line summary. Each row pairs a canonical command with its
/// argument hint and the summary the popup-completion menu renders in
/// its description column; the synonym column is derived from the
/// [`SYNONYMS`] table (a command may carry more than one — `:help` has
/// `:h` and `:?`). `help_text` renders the grouped help block from these
/// rows, and [`command_summary`] looks a summary up by canonical name,
/// so the two can never drift.
struct HelpRow {
    /// The canonical command name (one of [`CANONICAL_COMMANDS`]).
    canonical: &'static str,
    /// The argument hint shown after the spellings (`<module-path>`),
    /// empty for a no-argument command.
    arg: &'static str,
    /// The one-line description rendered in `:help` and in the popup
    /// menu's description column.
    summary: &'static str,
}

/// The `:help` rows, split into the two sections `:help` prints —
/// inspection commands first, session controls last. Drives both the
/// rendered help block and the per-command popup-menu description.
const HELP_SECTIONS: &[(&str, &[HelpRow])] = &[
    (
        "Inspection",
        &[
            HelpRow {
                canonical: "enter",
                arg: "<module-path>",
                summary: "work in a module with its private names in scope",
            },
            HelpRow {
                canonical: "signature",
                arg: "<name>",
                summary: "print a name's declaration header",
            },
            HelpRow {
                canonical: "source",
                arg: "<name>",
                summary: "print a name's canonical source",
            },
            #[cfg(feature = "repl")]
            HelpRow {
                canonical: "view",
                arg: "<name>",
                summary: "open the checked source at a declaration",
            },
            HelpRow {
                canonical: "t",
                arg: "<expr>",
                summary: "print an expression's (or name's) type",
            },
            HelpRow {
                canonical: "pure",
                arg: "<name-or-expression>",
                summary: "report whether an expression or function is pure",
            },
            HelpRow {
                canonical: "normalize",
                arg: "<expr>",
                summary: "print an expression's residual normal form",
            },
            HelpRow {
                canonical: "doc",
                arg: "<name>",
                summary: "render a name's doc-comment + signature",
            },
            HelpRow {
                canonical: "ls",
                arg: "[-v] [<module>]",
                summary: "list a module's items (`-v` for full signatures)",
            },
            HelpRow {
                canonical: "mods",
                arg: "",
                summary: "list loaded modules (* marks current)",
            },
            HelpRow {
                canonical: "packages",
                arg: "[<package>]",
                summary: "list `*.pkg.kio` packages, or view one's contract",
            },
            HelpRow {
                canonical: "scope",
                arg: "[-v]",
                summary: "list everything in the current scope (`-v` for signatures)",
            },
            HelpRow {
                canonical: "undef",
                arg: "[-r] <name>",
                summary: "remove a prompt definition (-r also removes its callers)",
            },
            HelpRow {
                canonical: "leave",
                arg: "",
                summary: "return to the scratch module",
            },
            HelpRow {
                canonical: "which",
                arg: "<name>",
                summary: "which loaded module declares a name",
            },
            HelpRow {
                canonical: "refs",
                arg: "<name>",
                summary: "every reference to a name",
            },
        ],
    ),
    (
        "Session",
        &[
            HelpRow {
                canonical: "help",
                arg: "",
                summary: "show REPL commands and how to use them",
            },
            HelpRow {
                canonical: "reset",
                arg: "",
                summary: "drop every loaded module",
            },
            HelpRow {
                canonical: "quit",
                arg: "",
                summary: "leave the REPL",
            },
        ],
    ),
];

/// The one-line summary for a **canonical** command name, or `None`
/// when the name isn't a known command. The completer folds synonyms
/// through [`canonical_name`] before looking the summary up; the popup
/// menu renders the result in its description column.
pub fn command_summary(canonical: &str) -> Option<&'static str> {
    HELP_SECTIONS
        .iter()
        .flat_map(|(_, rows)| rows.iter())
        .find(|row| row.canonical == canonical)
        .map(|row| row.summary)
}

/// Every command spelling — canonical names plus short synonyms —
/// each with a leading `:`. Tab completion draws `:command`
/// candidates from this list.
pub fn all_command_spellings() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in CANONICAL_COMMANDS {
        v.push(format!(":{c}"));
    }
    for (short, _) in SYNONYMS {
        v.push(format!(":{short}"));
    }
    v.sort();
    v
}

/// Short → long synonym pairs. Each pair is one command under two
/// names. `canonical_name` consults this to fold a short spelling
/// onto its long form.
const SYNONYMS: &[(&str, &str)] = &[
    ("q", "quit"),
    ("h", "help"),
    ("?", "help"),
    ("type", "t"),
    ("norm", "normalize"),
    ("sig", "signature"),
    ("src", "source"),
    ("list", "ls"),
    ("modules", "mods"),
    ("pkgs", "packages"),
    ("references", "refs"),
];

/// What a command's argument position completes to. The tab
/// completer consults this (via [`completion_shape`]) to filter the
/// candidate pool by what each command actually takes, so `:enter`
/// offers module paths only and `:mods` offers nothing.
///
/// This is independent of the line reader — `repl/03`'s reedline
/// switch consults the same table unchanged; only the rendering of
/// the chosen candidates moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionShape {
    /// No argument completes — a no-arg command (`:mods` / `:help` /
    /// `:reset` / `:quit` / `:scope`).
    None,
    /// A module path — `:enter` / `:ls`.
    ModulePath,
    /// The name-discovery shape for dual value queries `:t` and `:pure`.
    NameOrFqn,
    /// A definition entered at this prompt, optionally preceded by `-r`.
    PromptDefinition,
    /// A single declaration selector, bare or qualified, including operators.
    NameFqnOrOp,
    /// A declaration selector or builtin name — `:doc` / `:which`.
    NameFqnOpOrBuiltin,
    /// An expression slot completed from its parsed context and scope.
    Expression,
}

/// The [`CompletionShape`] for a **canonical** command name (one of
/// [`CANONICAL_COMMANDS`]). The caller folds synonyms through
/// [`canonical_name`] first; an unrecognized name yields
/// [`CompletionShape::None`] (nothing to complete).
pub fn completion_shape(canonical_command: &str) -> CompletionShape {
    match canonical_command {
        // Module-path arguments.
        "enter" | "ls" => CompletionShape::ModulePath,
        // Named-item views that resolve an operator binding too.
        #[cfg(feature = "repl")]
        "view" => CompletionShape::NameFqnOrOp,
        "signature" | "source" | "refs" => CompletionShape::NameFqnOrOp,
        "undef" => CompletionShape::PromptDefinition,
        "doc" => CompletionShape::NameFqnOpOrBuiltin,
        // Name / FQN arguments without operators.
        "t" | "pure" => CompletionShape::NameOrFqn,
        "which" => CompletionShape::NameFqnOpOrBuiltin,
        // A bare expression — no candidate set.
        "normalize" => CompletionShape::Expression,
        // No-argument commands (and anything unrecognized) complete
        // to nothing.
        _ => CompletionShape::None,
    }
}

/// The input categories accepted by an argument-taking command.
///
/// An [`Expression`](Self::Expression) slot takes only a Kio value
/// expression. A [`Fqn`](Self::Fqn) slot takes a name or fully-qualified
/// path that denotes a declared entity. [`NameOrExpression`](Self::NameOrExpression)
/// keeps those two categories distinct while accepting either: `:t`
/// and `:pure` resolve a name/FQN as a named item, and otherwise
/// type-check an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandMode {
    /// The argument is an expression to inspect — `:normalize`.
    Expression,
    /// The argument is either a name/FQN or an expression — `:type` /
    /// `:pure`.
    NameOrExpression,
    /// The argument denotes a declared entity by name or fully-qualified
    /// path — `:enter` / `:ls` / `:signature` / `:doc` /
    /// `:source` / `:which` / `:refs`.
    Fqn,
}

impl CommandMode {
    /// Whether this mode admits a Kio expression input.
    pub(crate) const fn accepts_expression(self) -> bool {
        matches!(self, Self::Expression | Self::NameOrExpression)
    }

    /// Whether this mode admits a declared name or FQN input.
    #[cfg(test)]
    const fn accepts_name(self) -> bool {
        matches!(self, Self::Fqn | Self::NameOrExpression)
    }
}

/// The [`CommandMode`] a **canonical** command accepts for its argument,
/// or `None` for a no-argument command (`:mods` / `:scope` / the
/// session controls). The caller folds synonyms through
/// [`canonical_name`] first.
///
/// This is the single source of truth for the value-vs-declared-entity
/// seam: every command's per-site failure path looks its mode up here
/// (via [`hint_for`]) rather than naming a [`CommandMode`] literal, so
/// the seam can't drift command-to-command.
pub(crate) fn command_mode(canonical_command: &str) -> Option<CommandMode> {
    match canonical_command {
        // Dual query — resolve a name/FQN or type-check an expression.
        "t" | "pure" => Some(CommandMode::NameOrExpression),
        // Value slot — an expression to inspect.
        "normalize" => Some(CommandMode::Expression),
        #[cfg(feature = "repl")]
        "view" => Some(CommandMode::Fqn),
        // Declared-entity slots — a name or fully-qualified path.
        "enter" | "ls" | "undef" | "signature" | "doc" | "source" | "which" | "refs" => {
            Some(CommandMode::Fqn)
        }
        // No-argument commands have no mode to commit.
        _ => None,
    }
}

/// The fallible sibling-command correction for a single-category command
/// that **failed in its own mode**. A [`NameOrExpression`](CommandMode::NameOrExpression)
/// command has no mismatch between these categories and never returns a hint.
///
/// Returns `Some(hint)` only when `arg` *syntactically looks like the
/// other mode* than `mode` — a cheap lexer-level guess that **only
/// gates the hint**. The caller appends the hint to the command's own
/// failure diagnostic; it never overrides a command that succeeds in
/// its own mode, and the REPL never silently re-dispatches to the
/// sibling. The order is fixed at the call sites: (1) run the argument
/// in the command's own mode; (2) only if that fails; (3) only if this
/// returns `Some`.
///
/// - An [`Expression`](CommandMode::Expression)-slot argument with
///   *FQN shape* — a slash-qualified path (`foo/bar.Foo`), which
///   denotes a declared entity rather than a value — suggests the
///   declared-entity views `:signature` / `:doc`.
/// - An [`Fqn`](CommandMode::Fqn)-slot argument that is a *compound
///   expression* (`1 + 2`, `foo()`) suggests the value views `:type` /
///   `:normalize`.
///
/// The shape test delegates to [`classify_input`], so it tracks
/// the syntactically unambiguous FQN form: a slash module path plus a
/// dot item.
fn mode_mismatch_hint(mode: CommandMode, arg: &str) -> Option<String> {
    match (mode, classify_input(arg)?) {
        // An expression slot handed a slash FQN: it denotes a declared
        // entity, not a value. Dotted-only names stay in the value /
        // member namespace and do not trip this hint.
        (CommandMode::Expression, InputKind::BareName(name))
            if name.contains('/') && name.contains('.') =>
        {
            Some(format!(
                "`{name}` looks like a qualified name — `:signature {name}` prints its \
                     declaration header, `:doc {name}` its doc-comment + signature"
            ))
        }
        // An FQN slot handed a compound expression: it's a value to
        // inspect, not a declared entity.
        (CommandMode::Fqn, InputKind::Compound(expr)) => Some(format!(
            "`{expr}` looks like an expression — `:type {expr}` prints its type, \
             `:normalize {expr}` its residual normal form"
        )),
        // The dual queries accept both categories, so neither one is a mode
        // mismatch.
        (CommandMode::NameOrExpression, _) => None,
        _ => None,
    }
}

/// Append the fallible sibling-command correction to `diagnostic` when
/// `arg` — handed to `canonical_command`, which has just failed in its
/// own mode — syntactically looks like the other mode. The command's
/// mode is looked up in [`command_mode`] (the single source of truth
/// for the value-vs-declared-entity seam); a command with no committed
/// mode, or an argument shaped for the command's own mode, yields the
/// diagnostic unchanged — the hint is purely additive.
fn hint_for(diagnostic: String, canonical_command: &str, arg: &str) -> String {
    if matches!(
        canonical_command,
        "signature" | "source" | "view" | "doc" | "which" | "refs"
    ) {
        match declaration_query(arg) {
            Ok(_) => return diagnostic,
            Err(error)
                if arg.contains(".(") || arg.contains(".op ") || arg.contains(".op_var ") =>
            {
                return format!(
                    "invalid declaration selector `{arg}`: {}",
                    error.diagnostic().message
                );
            }
            Err(_) => {}
        }
    }
    match command_mode(canonical_command).and_then(|mode| mode_mismatch_hint(mode, arg)) {
        Some(hint) => format!("{diagnostic}\n  {hint}"),
        None => diagnostic,
    }
}

/// Fold a command spelling (without the leading `:`) onto its
/// canonical name. An already-canonical name maps to itself; an
/// unknown name maps to itself too (the caller reports it as
/// unknown, or — for the completer — folds it to
/// [`CompletionShape::None`]).
pub(crate) fn canonical_name(spelling: &str) -> &str {
    // `t` / `ls` / `mods` / `refs` are the canonical short forms;
    // their long synonyms (`type` / `list` / `modules` /
    // `references`) fold *onto* them, and `q` / `h`
    // fold onto their long canonical forms.
    for (short, long) in SYNONYMS {
        if spelling == *short {
            return long;
        }
    }
    spelling
}

/// Per-command usage hint for the "missing argument" diagnostic.
/// Lets `:doc` / `:t` / `:pure` / `:source` / `:signature` / `:normalize` /
/// `:enter` / `:leave` / `:which` / `:refs` each tell the user what shape
/// they expected, rather than a generic "see `:help`" pointer.
fn usage_for(canonical: &str) -> String {
    match canonical {
        "doc" => "Usage: :doc <name> — render a name's doc-comment + signature, or a \
                  loaded module's summary"
            .to_owned(),
        "t" => "Usage: :type <name-or-expression> — print the synthesized type \
                  (`:t` is the short form)"
            .to_owned(),
        "pure" => "Usage: :pure <name-or-expression> — report whether an expression or \
                   function is pure"
            .to_owned(),
        #[cfg(feature = "repl")]
        "view" => "Usage: :view <name> — open the checked source at a declaration".to_owned(),
        "source" => "Usage: :source <name> — print a name's canonical source, \
                  prefixed by any preceding `//`/`///` comment block"
            .to_owned(),
        "signature" => "Usage: :signature <name> — print a name's declaration header".to_owned(),
        "normalize" => {
            "Usage: :normalize <expression> — print an expression's residual normal form".to_owned()
        }
        "enter" => "Usage: :enter <module-path> — load a regular module (and its \
                  import-closure)"
            .to_owned(),
        "undef" => "Usage: :undef [-r] <name> — remove a prompt definition".to_owned(),
        "which" => "Usage: :which <name> — report which loaded module declares a name".to_owned(),
        "refs" => "Usage: :refs <name> — list every reference to a name across loaded \
                  modules"
            .to_owned(),
        other => format!("`:{other}` needs an argument — see `:help`"),
    }
}

/// Parse one REPL input line into a [`Command`].
///
/// A line beginning with `:` is a meta-command: the first
/// whitespace-delimited token after the `:` is the command name
/// (synonyms accepted); the remainder, trimmed, is the single
/// argument. Commands that take no argument reject a non-empty
/// remainder; commands that need one reject an empty remainder.
///
/// A line that does not begin with `:` is an expression query —
/// [`Command::Expr`] carries the raw line; the dispatcher classifies
/// it as a bare name or a compound expression at run time.
/// Split a `-v` (verbose) flag out of a `:ls` / `:scope` argument
/// remainder. Returns `(verbose, rest)` where `rest` is the argument
/// with the flag token removed and re-trimmed. The flag is recognised
/// in any whitespace-delimited position (`:ls -v a/b`, `:ls a/b -v`);
/// only the exact token `-v` counts, so a module named `-v`-anything is
/// untouched.
fn split_verbose_flag(arg: &str) -> (bool, String) {
    let mut verbose = false;
    let kept: Vec<&str> = arg
        .split_whitespace()
        .filter(|tok| {
            if *tok == "-v" {
                verbose = true;
                false
            } else {
                true
            }
        })
        .collect();
    (verbose, kept.join(" "))
}

pub fn parse_command(line: &str) -> Result<Command, ParseError> {
    let line = line.trim();
    let Some(rest) = line.strip_prefix(':') else {
        // Interpret the input in the active scope when the command runs.
        return Ok(Command::Expr(line.to_owned()));
    };
    let rest = rest.trim_start();
    if rest.is_empty() {
        return Err(ParseError(
            "empty command — type `:help` for the command list".to_owned(),
        ));
    }
    // Split into the command word and the argument remainder.
    let (word, arg) = match rest.split_once(char::is_whitespace) {
        Some((w, a)) => (w, a.trim()),
        None => (rest, ""),
    };
    let name = canonical_name(word);

    /// Require a non-empty argument; produce a usage-hint error
    /// otherwise. The hint is per-command so the user sees what
    /// shape the command expected, rather than a generic "see
    /// `:help`" pointer.
    fn need_arg<'a>(name: &str, arg: &'a str) -> Result<&'a str, ParseError> {
        if arg.is_empty() {
            Err(ParseError(usage_for(name)))
        } else {
            Ok(arg)
        }
    }

    /// Reject an argument for a no-argument command.
    fn no_arg(name: &str, arg: &str) -> Result<(), ParseError> {
        if arg.is_empty() {
            Ok(())
        } else {
            Err(ParseError(format!(
                "`:{name}` takes no argument (got `{arg}`)"
            )))
        }
    }

    match name {
        "enter" => Ok(Command::Enter(need_arg("enter", arg)?.to_owned())),
        "t" => Ok(Command::Type(need_arg("t", arg)?.to_owned())),
        "pure" => Ok(Command::Pure(need_arg("pure", arg)?.to_owned())),
        "signature" => Ok(Command::Signature(need_arg("signature", arg)?.to_owned())),
        "normalize" => Ok(Command::Normalize(need_arg("normalize", arg)?.to_owned())),
        "doc" => Ok(Command::Doc(need_arg("doc", arg)?.to_owned())),
        #[cfg(feature = "repl")]
        "view" => Ok(Command::View(need_arg("view", arg)?.to_owned())),
        "source" => Ok(Command::Source(need_arg("source", arg)?.to_owned())),
        "ls" => {
            let (verbose, module_arg) = split_verbose_flag(arg);
            Ok(Command::Ls {
                module: if module_arg.is_empty() {
                    None
                } else {
                    Some(module_arg)
                },
                verbose,
            })
        }
        "undef" => {
            let words = arg.split_whitespace().collect::<Vec<_>>();
            let (name, recursive) = match words.as_slice() {
                [name] if *name != "-r" => (*name, false),
                ["-r", name] if *name != "-r" => (*name, true),
                _ => return Err(ParseError(usage_for("undef"))),
            };
            Ok(Command::Undef {
                name: name.to_owned(),
                recursive,
            })
        }
        "leave" => {
            no_arg("leave", arg)?;
            Ok(Command::Leave)
        }
        "which" => Ok(Command::Which(need_arg("which", arg)?.to_owned())),
        "refs" => Ok(Command::Refs(need_arg("refs", arg)?.to_owned())),
        "mods" => {
            no_arg("mods", arg)?;
            Ok(Command::Mods)
        }
        "packages" => Ok(Command::Packages(if arg.is_empty() {
            None
        } else {
            Some(arg.to_owned())
        })),
        "scope" => {
            let (verbose, rest) = split_verbose_flag(arg);
            // `:scope` takes no positional argument — only the `-v` flag.
            no_arg("scope", &rest)?;
            Ok(Command::Scope { verbose })
        }
        "help" => {
            no_arg("help", arg)?;
            Ok(Command::Help)
        }
        "quit" => {
            no_arg("quit", arg)?;
            Ok(Command::Quit)
        }
        "reset" => {
            no_arg("reset", arg)?;
            Ok(Command::Reset)
        }
        other => Err(ParseError(format!(
            "unknown command `:{other}` — type `:help` for the command list"
        ))),
    }
}

impl Command {
    pub(super) fn selector_spelling_error(&self) -> Option<PromptSyntaxError> {
        let selector = match self {
            Command::Doc(name)
            | Command::Signature(name)
            | Command::Source(name)
            | Command::Which(name)
            | Command::Refs(name) => Some(name),
            #[cfg(feature = "repl")]
            Command::View(name) => Some(name),
            _ => None,
        }?;
        // A qualified operator selector is not an expression. Give its
        // grammar first choice, including the role of each module segment.
        match declaration_query(selector) {
            Err(error) if error.is_definite_name_error() => {
                Some(PromptSyntaxError::direct(selector, error))
            }
            Ok(_) => None,
            Err(_) => classify_input_for_repl(selector)
                .err()
                .filter(PromptSyntaxError::is_definite_name_error),
        }
    }

    /// Run this command against `session`, formatting output with
    /// `palette`. The returned [`Outcome`] carries the text to print
    /// and whether the loop continues.
    pub fn run(
        &self,
        saved: &mut Session,
        prompt: &mut super::Prompt,
        palette: Palette,
    ) -> Outcome {
        if let Some(error) = self.selector_spelling_error() {
            return Outcome::say(error.render(palette.mode()));
        }
        if matches!(
            self,
            Command::Type(_)
                | Command::Pure(_)
                | Command::Normalize(_)
                | Command::Scope { .. }
                | Command::Ls { module: None, .. }
        ) && let Err(e) = prompt.prepare(saved)
        {
            return Outcome::say(prompt_failure(e, palette));
        }
        {
            #[cfg(feature = "repl")]
            if let Command::View(name) = self
                && let Some(source) = prompt.unavailable_source(saved.current(), name)
            {
                return ViewTarget {
                    name: saved.current().unwrap_or("__scratch__").into(),
                    path: None,
                    text: source.to_owned(),
                    offset: 0,
                    scratch: true,
                }
                .open();
            }
            if let Command::Source(name) = self
                && let Some(source) = prompt.unavailable_source(saved.current(), name)
            {
                return Outcome::say(highlight(source, palette));
            }
            if let Command::Scope { verbose } = self {
                let mut output = cmd_scope(prompt.scope(saved), *verbose, palette);
                let advice = prompt.active_advice(saved.current());
                if !advice.is_empty() {
                    output.push('\n');
                    output.push_str(&advice);
                }
                return Outcome::say(output);
            }
        }
        let session = prompt.scope_mut(saved);
        match self {
            Command::Enter(path) => {
                let previous = saved.current().map(str::to_owned);
                let mut message = cmd_enter(saved, path, palette);
                let switched = previous.as_deref() != saved.current();
                let notices = if prompt.needs_recheck(saved) {
                    prompt.recheck(saved)
                } else if switched && let Some(key) = saved.current() {
                    prompt.restore(saved, key)
                } else {
                    Vec::new()
                };
                for notice in notices {
                    let _ = writeln!(message);
                    message.push_str(&present_error(notice, palette));
                }
                if previous.is_none()
                    && switched
                    && let Some(hint) = prompt.entry_hint(saved)
                {
                    let _ = writeln!(message);
                    message.push_str(&hint);
                }
                Outcome::say(message)
            }
            Command::Undef { name, recursive } => Outcome::say(
                prompt
                    .undefine(saved, name, *recursive)
                    .unwrap_or_else(|e| prompt_failure(e, palette)),
            ),
            Command::Type(arg) => Outcome::say(cmd_type(session, arg, palette)),
            Command::Pure(arg) => Outcome::say(cmd_pure_with_palette(session, arg, palette)),
            Command::Signature(name) => Outcome::say(cmd_signature(session, name, palette)),
            Command::Normalize(expr) => Outcome::say(cmd_normalize(session, expr, palette)),
            Command::Expr(input) => match prompt.define(saved, input) {
                Ok(true) => Outcome::say(String::new()),
                Ok(false) => match prompt.prepare(saved) {
                    Ok(()) => Outcome::say(cmd_expr(prompt.scope_mut(saved), input, palette)),
                    Err(e) => Outcome::say(prompt_failure(e, palette)),
                },
                Err(e) => Outcome::say(prompt_failure(e, palette)),
            },
            Command::Doc(name) => Outcome::say(cmd_doc(session, name, palette)),
            Command::Source(name) => Outcome::say(cmd_source(session, name, palette)),
            #[cfg(feature = "repl")]
            Command::View(name) => cmd_view(session, name),
            Command::Ls { module, verbose } => {
                Outcome::say(cmd_ls(session, module.as_deref(), *verbose, palette))
            }
            Command::Mods => Outcome::say(cmd_mods(saved)),
            Command::Packages(name) => Outcome::say(cmd_packages(saved, name.as_deref(), palette)),
            Command::Leave => {
                prompt.leave_visit();
                saved.leave();
                Outcome::say("back in scratch".into())
            }
            Command::Which(name) => Outcome::say(cmd_which(session, name)),
            Command::Refs(name) => {
                let (scope, selected) = session.declarations_for(name);
                Outcome::say(cmd_refs(scope, selected))
            }
            Command::Scope { verbose } => Outcome::say(cmd_scope(session, *verbose, palette)),
            Command::Help => Outcome::say(help_text()),
            Command::Reset => {
                *prompt = super::Prompt::default();
                saved.leave();
                Outcome::say("session reset — no modules loaded".to_owned())
            }
            Command::Quit => Outcome::quit(),
        }
    }
}

// ── :enter ───────────────────────────────────────────────────────────────────

/// `:enter <module-path>` — load a module and its `import`-closure.
///
/// The whole load commits or fails atomically: the package is
/// type-checked as a unit (any type error aborts the load), the
/// module path must name a module the package defines, and every
/// local `import`-closure dependency is staged alongside. On success
/// the new modules join the session and the explicit one becomes
/// current.
/// Startup-load entry — load `module_path` and its `import`-closure into the
/// session, suppressing the per-module "loaded …" status line. Used
/// by the startup auto-load path (see [`super::initial_load`]) where
/// the banner enumerates the full result and per-module output would
/// be noise. Returns the empty string on success, or the planner's
/// failure message on failure (the caller decides how to surface it).
#[cfg(feature = "repl")]
pub fn cmd_enter_for_startup(session: &mut Session, module_path: &str, palette: Palette) -> String {
    // Delegate to the user-facing entry; discard the success status
    // (the banner already enumerates loaded modules), keep the
    // failure status (a load can fail with the package half-broken,
    // and a silent failure would leave the user wondering).
    let out = cmd_enter(session, module_path, palette);
    if session.module(module_path).is_some() {
        String::new()
    } else {
        out
    }
}

fn cmd_enter(session: &mut Session, arg: &str, palette: Palette) -> String {
    let key = module_arg_to_key(arg);
    let surface = surface_module_path(&key);

    // Entering a module changes focus. Recheck the program only if the
    // inputs changed, including a save since the terminal's last scan.
    let replacement = if session.detect_source_changes().is_empty() {
        None
    } else {
        match session.refreshed() {
            Ok(candidate) => Some(candidate),
            Err(failure) => {
                return format!(
                    "load aborted — the package does not type-check:\n{}",
                    render_failure(
                        &failure,
                        if palette == Palette::Plain {
                            crate::diagnostic::ColorMode::Never
                        } else {
                            crate::diagnostic::ColorMode::Always
                        },
                    )
                );
            }
        }
    };
    let candidate = replacement.as_ref().unwrap_or(session);

    // The path must name a regular module.
    if candidate.module_file(&key).is_none() {
        let known = candidate.package_module_paths();
        let mut msg = format!("no regular module `{surface}`");
        if !known.is_empty() {
            let surface_known: Vec<String> = known.iter().map(|k| surface_module_path(k)).collect();
            let _ = write!(msg, "\n  regular modules: {}", surface_known.join(", "));
        }
        // A compound-expression argument suggests the value views.
        return hint_for(msg, "enter", arg);
    }

    // Stage the explicit module plus its transitive local
    // `import`-closure. Only modules present in the current package
    // analysis are session-loadable.
    let staged = match candidate.plan_load(&key) {
        Ok(s) => s,
        Err(msg) => return msg,
    };

    if let Some(candidate) = replacement {
        *session = candidate;
    }
    session.commit_load(&key, &staged);

    // Report what was loaded.
    let mut out = format!("entered {}", highlight(&surface, palette));
    let implicit: Vec<String> = staged
        .iter()
        .map(|s| s.path.as_str())
        .filter(|p| *p != key)
        .map(surface_module_path)
        .collect();
    if !implicit.is_empty() {
        let _ = write!(out, "\n  pulled in: {}", implicit.join(", "));
    }
    out
}

// ── :t ──────────────────────────────────────────────────────────────────────

/// `:t <name-or-expression>` — print the synthesized type.
///
/// `:t` is the pure type query. A bare *name* resolves through the
/// current scope (or by FQN) to a top-level item: a `fn`
/// reports its function type. A nominal type or type alias is a
/// type-level name — it binds no value — and is a kind-aware error
/// (the same message shape `kio doc check` produces for `@type`). A
/// `lit` gets its concrete type from each use site, so the query must
/// include an annotation.
/// Any other expression is type-checked and its synthesized type is
/// printed. A path-shaped bare-name token sequence can belong to either
/// category: a resolvable name/FQN or loaded module stays on the name branch,
/// while an unresolved shape that parses as a value path (such as
/// `alias.item`) or with the current module's `/` operator uses the expression
/// branch.
fn cmd_type(session: &mut Session, arg: &str, palette: Palette) -> String {
    if session.is_value(arg) {
        return cmd_type_expression(session, arg, palette);
    }
    let classification = match classify_input_for_repl(arg) {
        Ok(kind) => kind,
        Err(error) if error.is_definite_name_error() => return error.render(palette.mode()),
        Err(error) => return invalid_input_with_cause(arg, &error.render(palette.mode())),
    };
    match classification {
        // The lexer classifies alias-qualified value paths (`value.item`),
        // item FQNs (`left/value.item`), and slash-only operator expressions
        // (`left/right`) as bare names. An entity that actually resolves wins.
        // Otherwise, let the current expression grammar decide whether this
        // path-shaped spelling belongs to the value category before reporting
        // the name-resolution error.
        Some(InputKind::BareName(name))
            if (name.contains('.') || name.contains('/'))
                && session.declarations_for(&name).1 == name
                && resolve_name(session, &name).is_none()
                && resolve_module_arg(session, &name).is_none()
                && expr_parse(session, &name).is_some() =>
        {
            cmd_type_expression(session, &name, palette)
        }
        // Any other bare-name shape — including a resolvable FQN — uses
        // the declared-name branch.
        Some(InputKind::BareName(name)) => cmd_type_name(session, &name, palette),
        // A compound expression — query it and report its type.
        Some(InputKind::Compound(expr)) => cmd_type_expression(session, &expr, palette),
        // The argument does not even tokenize.
        None => invalid_bare_input(arg),
    }
}

/// The expression branch of [`cmd_type`].
fn cmd_type_expression(session: &mut Session, expr: &str, palette: Palette) -> String {
    match query_expr_for_repl(session, expr) {
        Ok(result) => render_expr_type(session, expr, &result, palette),
        Err(ReplExprQueryError::Syntax(error)) => {
            invalid_input_with_cause(expr, &error.render(palette.mode()))
        }
        Err(ReplExprQueryError::Query(ExprQueryError::Syntax(message))) => {
            invalid_input_with_cause(
                expr,
                &brief_colored(ProblemCode::ParseError, &message, palette.mode()),
            )
        }
        // A parseable expression that fails to type-check (or a
        // package / no-module failure) reports its own diagnostic.
        Err(e) => hint_for(render_expr_error(&e, palette), "t", expr),
    }
}

/// The bare-name branch of `:t`: resolve `name` to a top-level item
/// and report its type or a kind-aware error.
fn cmd_type_name(session: &Session, written: &str, palette: Palette) -> String {
    let (session, name) = session.declarations_for(written);
    let Some(found) = resolve_name(session, name).or_else(|| resolve_operator(session, name))
    else {
        // A module path (`op/main`) is a `BareName` via the `/`-only
        // shape, but a module is not a value — `:t` has no type to
        // report. Point at `:ls`, which lists the module's items.
        if !name.contains('.')
            && let Some(module_path) = resolve_module_arg(session, name)
        {
            let surface = surface_module_path(&module_path);
            return format!(
                "`{surface}` is a module, not a value — `:ls {surface}` lists its items"
            );
        }
        // This spelling reached the name branch but did not resolve. Keep the
        // named-entity diagnostic (with any applicable view hint) instead of
        // reclassifying it after expression parsing has already declined it.
        return hint_for(unresolved(session, name), "t", name);
    };
    if matches!(
        found.doc_entry(),
        Some(crate::doc_entry::DocEntry::LabelNominal { .. })
    ) {
        return type_level_error(&found.display_name, "a nominal type");
    }
    match &found.item {
        Item::FnDef(f) => {
            let ty = session
                .binding(&found.module_path, &found.short_name)
                .map_or_else(
                    || crate::pretty::pretty_type(&fn_def_type(f)),
                    |value| value.ty.clone(),
                );
            format!(
                "{} : {}",
                highlight(&found.display_name, palette),
                highlight_type(&ty, palette)
            )
        }
        Item::RecGroup(g, _) => {
            let Some(f) = rec_group_module_members(g).find(|f| f.name == found.short_name) else {
                unreachable!(
                    "resolved rec-group item is missing member `{}`",
                    found.short_name
                );
            };
            let ty = fn_def_type(f);
            format!(
                "{} : {}",
                highlight(&found.display_name, palette),
                highlight_type(&crate::pretty::pretty_type(&ty), palette)
            )
        }
        Item::TypeRecGroup(group) => match group.members.iter().find(|member| match member {
            crate::ast::TypeRecMember::TypeAlias(alias) => alias.name == found.short_name,
            crate::ast::TypeRecMember::Newtype(newtype) => newtype.name == found.short_name,
            crate::ast::TypeRecMember::Labels(labels, _) => {
                labels.type_alias_name.as_deref() == Some(found.short_name.as_str())
            }
        }) {
            Some(crate::ast::TypeRecMember::TypeAlias(_)) => {
                type_level_error(&found.display_name, "a type alias")
            }
            Some(crate::ast::TypeRecMember::Newtype(_)) => {
                type_level_error(&found.display_name, "a nominal type")
            }
            Some(crate::ast::TypeRecMember::Labels(_, _)) => {
                type_level_error(&found.display_name, "a type alias")
            }
            None => unreachable!(
                "resolved type-recursive group is missing member `{}`",
                found.short_name
            ),
        },
        // A type-level name binds no value — `:type` is a kind-aware
        // error, phrased the same way the Kiodoc `@type` directive is.
        Item::Newtype(_) => type_level_error(&found.display_name, "a nominal type"),
        Item::TypeAlias(_) => type_level_error(&found.display_name, "a type alias"),
        Item::LiteralAlias(_, _) => literal_alias_type_error(&found.display_name, written),
        Item::Labels(_, _) => type_level_error(&found.display_name, "a type alias"),

        Item::Op(_, _) => format!(
            "`{}` is an operator binding — use `:source {}`",
            found.display_name, found.display_name
        ),
        Item::VariadicOperator(_, _) => format!(
            "`{}` is a variadic operator binding — use `:source {}`",
            found.display_name, found.display_name
        ),
        Item::Equiv(_, _) => format!("`{}` is an `equiv` declaration", found.display_name),
        Item::Macro(_, _) => format!("`{}` is a macro declaration", found.display_name),
        // A `host fn` binds a value (its declared function type); a
        // `host type` is type-level.
        Item::HostFn(_) => match crate::pretty::pretty_item_type(&found.item) {
            Some(ty) => format!(
                "{} : {}",
                highlight(&found.display_name, palette),
                highlight_type(&ty, palette)
            ),
            None => type_level_error(&found.display_name, "a `host type`"),
        },
        Item::HostType(_) => type_level_error(&found.display_name, "a `host type`"),
    }
}

/// The kind-aware "`:type` on a type-level name" diagnostic — the
/// REPL twin of `kio doc check`'s `@type` rejection.
fn type_level_error(name: &str, kind: &str) -> String {
    format!("`{name}` is {kind}; `:type` expects a value binding (fn or host fn)")
}

fn literal_alias_type_error(name: &str, written: &str) -> String {
    if written.contains(['.', '/']) {
        format!(
            "`{name}` is a literal alias; annotate its local name with a type in square brackets"
        )
    } else {
        format!(
            "`{name}` is a literal alias; use an annotated expression such as `{written}[Type]`"
        )
    }
}

// ── :pure ───────────────────────────────────────────────────────────────────────

/// `:pure <name-or-expression>` — report the compiler's purity verdict.
///
/// A resolvable name or FQN reads the declaration's purity contract. An
/// expression is checked in a synthetic `pure fn` body; a structural retry in
/// an ordinary function distinguishes an impure expression from invalid input.
/// Neither branch evaluates the queried value.
#[cfg(test)]
fn cmd_pure(session: &mut Session, arg: &str) -> String {
    cmd_pure_with_palette(session, arg, Palette::Plain)
}

fn cmd_pure_with_palette(session: &mut Session, arg: &str, palette: Palette) -> String {
    if session.is_value(arg) {
        return cmd_pure_expression(session, arg, palette);
    }
    let classification = match classify_input_for_repl(arg) {
        Ok(kind) => kind,
        Err(error) if error.is_definite_name_error() => return error.render(palette.mode()),
        Err(error) => return invalid_input_with_cause(arg, &error.render(palette.mode())),
    };
    match classification {
        // Keep the same category boundary as `:t`: a declaration that resolves
        // wins, while a dotted value path or `/` operator expression that the
        // current parser accepts belongs to the expression branch.
        Some(InputKind::BareName(name))
            if (name.contains('.') || name.contains('/'))
                && session.declarations_for(&name).1 == name
                && resolve_name(session, &name).is_none()
                && resolve_module_arg(session, &name).is_none()
                && expr_parse(session, &name).is_some() =>
        {
            cmd_pure_expression(session, &name, palette)
        }
        Some(InputKind::BareName(name)) => cmd_pure_name(session, &name),
        Some(InputKind::Compound(expr)) => cmd_pure_expression(session, &expr, palette),
        None => invalid_bare_input(arg),
    }
}

/// The expression branch of [`cmd_pure`].
fn cmd_pure_expression(session: &mut Session, expr: &str, palette: Palette) -> String {
    match query_expr_purity_for_repl(session, expr) {
        Ok(verdict) => verdict.as_str().to_owned(),
        Err(ReplExprQueryError::Syntax(error)) => {
            invalid_input_with_cause(expr, &error.render(palette.mode()))
        }
        Err(ReplExprQueryError::Query(ExprQueryError::Syntax(message))) => {
            invalid_input_with_cause(
                expr,
                &brief_colored(ProblemCode::ParseError, &message, palette.mode()),
            )
        }
        Err(error) => hint_for(render_expr_error(&error, palette), "pure", expr),
    }
}

/// The declaration branch of [`cmd_pure`].
fn cmd_pure_name(session: &Session, name: &str) -> String {
    let (session, name) = session.declarations_for(name);
    let Some(found) = resolve_name(session, name).or_else(|| resolve_operator(session, name))
    else {
        if !name.contains('.')
            && let Some(module_path) = resolve_module_arg(session, name)
        {
            let surface = surface_module_path(&module_path);
            return format!(
                "`{surface}` is a module, not an executable value — `:ls {surface}` lists its items"
            );
        }
        return hint_for(unresolved(session, name), "pure", name);
    };
    if matches!(
        found.doc_entry(),
        Some(crate::doc_entry::DocEntry::LabelNominal { .. })
    ) {
        return purity_kind_error(&found.display_name, "a nominal type");
    }

    match found.selected_item() {
        Item::FnDef(function) => {
            if function.purity.is_pure() {
                "pure".to_owned()
            } else {
                "impure".to_owned()
            }
        }
        // Host functions are executable values whose implementation lies
        // outside the compiler's pure-function contract.
        Item::HostFn(_) => "impure".to_owned(),
        Item::Newtype(_) => purity_kind_error(&found.display_name, "a nominal type"),
        Item::TypeAlias(_) => purity_kind_error(&found.display_name, "a type alias"),
        Item::LiteralAlias(_, _) => purity_kind_error(&found.display_name, "a literal alias"),
        Item::Labels(_, _) => purity_kind_error(&found.display_name, "a type alias"),

        Item::Op(_, _) => purity_kind_error(&found.display_name, "an operator binding"),
        Item::VariadicOperator(_, _) => {
            purity_kind_error(&found.display_name, "a variadic operator binding")
        }
        Item::Equiv(_, _) => purity_kind_error(&found.display_name, "an `equiv` declaration"),
        Item::Macro(_, _) => purity_kind_error(&found.display_name, "a macro declaration"),
        Item::HostType(_) => purity_kind_error(&found.display_name, "a `host type`"),
        Item::RecGroup(_, _) => unreachable!("selected recursion-group item is not a function"),
        Item::TypeRecGroup(_) => {
            unreachable!("selected type-recursive-group item was not projected to its member")
        }
    }
}

fn purity_kind_error(name: &str, kind: &str) -> String {
    format!("`{name}` is {kind}; `:pure` expects an executable value binding (fn or host fn)")
}

// ── :normalize and bare expression queries ───────────────────────────────────

/// `:normalize <expression>` — print the residual normal form.
///
/// Type-checks and reduces the expression unconditionally — even a
/// bare name, which a bare-input line would otherwise treat as a
/// kind-aware shortcut. The output is the **residual NF**: the value
/// left after applying every reduction the host-independent partial
/// evaluator admits — β-reduction, `let`-unfolding, fn-call inlining,
/// intrinsic operations over already-expanded core terms. Pure expressions
/// collapse to ground values; host items remain as opaque atoms;
/// applications that can't be reduced residualize as `callee(arg, …)`.
fn cmd_normalize(session: &mut Session, expr: &str, palette: Palette) -> String {
    match query_expr_for_repl(session, expr) {
        Ok(result) => render_normal_form(&result, palette),
        // A syntax failure can still have the separate name/FQN shape. In
        // that case report the entity-view correction directly: calling it
        // "not a name" would contradict the shared input classifier. The
        // expression attempt must still come first because `/` can be a
        // registered operator and its right operand can be dotted.
        Err(ReplExprQueryError::Syntax(error)) => command_mode("normalize")
            .and_then(|mode| mode_mismatch_hint(mode, expr))
            .unwrap_or_else(|| invalid_input_with_cause(expr, &error.render(palette.mode()))),
        Err(ReplExprQueryError::Query(ExprQueryError::Syntax(message))) => {
            command_mode("normalize")
                .and_then(|mode| mode_mismatch_hint(mode, expr))
                .unwrap_or_else(|| {
                    invalid_input_with_cause(
                        expr,
                        &brief_colored(ProblemCode::ParseError, &message, palette.mode()),
                    )
                })
        }
        // On other failures, a qualified-name argument (which denotes a
        // declared entity, not a value to reduce) suggests the
        // declared-entity views.
        Err(e) => hint_for(render_expr_error(&e, palette), "normalize", expr),
    }
}

/// The syntactic kinds a bare input matches — an input can match more
/// than one (a bare identifier is both a [`name`](Self::name) and an
/// [`expression`](Self::expression)). Drives both the bare-input footer
/// and the command-error redirects, so the two never disagree on what an
/// input "is".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct BareInputKinds {
    /// Lexes as an identifier / operator / dotted path / fully-qualified
    /// path (`mod/path.item`) / module path. Name-*kind* even if it does
    /// not resolve — a "not found" is a separate message.
    name: bool,
    /// Parses as a Kio expression (a literal, an application, an operator
    /// expression — and a bare identifier, which is both).
    expression: bool,
    /// A loaded module's path (a `/`-joined path or a single identifier
    /// naming a loaded module). The `:ls` / `:leave` views key on this.
    module_path: bool,
}

impl BareInputKinds {
    /// `true` when the input matched no kind — neither a name, nor an
    /// expression, nor a module path.
    fn is_invalid(self) -> bool {
        !self.name && !self.expression && !self.module_path
    }
}

/// Classify a bare input into the kinds it matches against the current
/// session — the shared classifier behind the bare-input footer and the
/// command-error redirects.
fn bare_input_kinds(session: &Session, input: &str, expression: bool) -> BareInputKinds {
    let mut kinds = BareInputKinds::default();
    if let Some(InputKind::BareName(name)) = classify_input(input) {
        kinds.name = true;
        // A `/`-joined path, or a single identifier, that names a loaded
        // module is module-path-kind too. A mixed FQN (`mod/path.item`)
        // carries a `.` and denotes an item, not a module, so it is not.
        if !name.contains('.') && resolve_module_arg(session, &name).is_some() {
            kinds.module_path = true;
        }
    }
    kinds.expression = expression;
    kinds
}

/// Every command applicable to the matched `kinds` — canonical names,
/// in [`CANONICAL_COMMANDS`] order (the order `:help` lists them), so
/// every surface presents commands identically. The name and
/// module-path lists are curated judgments; the expression list
/// derives from [`command_mode`], since "takes an expression" is
/// exactly the property that makes a command applicable to expression
/// input. The map is verified against the actual command table by
/// [`applicable_commands_match_the_command_table`].
fn applicable_commands(kinds: BareInputKinds) -> Vec<&'static str> {
    let mut wanted: Vec<&'static str> = Vec::new();
    if kinds.name {
        wanted.extend(["signature", "doc", "source", "t", "pure", "refs", "which"]);
    }
    if kinds.expression {
        wanted.extend(
            CANONICAL_COMMANDS
                .iter()
                .copied()
                .filter(|c| command_mode(c).is_some_and(CommandMode::accepts_expression)),
        );
    }
    if kinds.module_path {
        wanted.extend(["ls", "doc", "which"]);
    }
    CANONICAL_COMMANDS
        .iter()
        .copied()
        .filter(|c| wanted.contains(c))
        .collect()
}

/// A bare (non-`:`) input query.
///
/// **Dispatch.** Each candidate command exposes a parser ([`doc_parse`],
/// [`expr_parse`]). The router tries them in order; the FIRST parser
/// to return `Some(_)` wins, and the dispatched command's own error
/// renderer (if needed) takes over from there. There is no separate
/// "can_handle" predicate — the parser IS the can-handle check, so
/// the dispatched command's parse step cannot diverge from the
/// router's choice.
///
/// 1. **`:doc`** wins for bare names — a single identifier, a dotted
///    path, an operator symbol, or a loaded module path. The doc-
///    comment + signature for the named item (or the module summary,
///    via [`cmd_doc`]) prints.
/// 2. **The expression views** win for anything that parses as a Kio
///    expression — a literal, an application, an operator expression.
///    Both the synthesized type and the residual normal form print:
///    host-touching expressions commonly stay stuck as residual trees,
///    and the type line is the reliable summary when they do.
///
/// After the default action runs, a one-line footer lists every command
/// applicable to the matched kind(s), so the user discovers the other
/// views of the same input. When the input matches **no** kind — neither
/// a name, an expression, nor a module path — the default action is
/// dropped and the invalid-input guidance includes the retained parser cause.
fn cmd_expr(session: &mut Session, input: &str, palette: Palette) -> String {
    if session.is_value(input) {
        return match query_expr_for_repl(session, input) {
            Ok(result) => format!(
                "{}\n{}",
                render_expr_type(session, input, &result, palette),
                render_normal_form(&result, palette)
            ),
            Err(e) => render_expr_error(&e, palette),
        };
    }
    if let Err(error) = classify_input_for_repl(input)
        && error.is_definite_name_error()
    {
        return error.render(palette.mode());
    }
    let expression = expr_parse_result(session, input);
    let kinds = bare_input_kinds(session, input, expression.is_ok());
    if kinds.is_invalid() {
        return match expression {
            Err(Some(error)) if error.is_definite_name_error() => error.render(palette.mode()),
            Err(Some(error)) => {
                let current = session.current().and_then(|path| session.module(path));
                super::scratch::declaration_diagnostic(
                    current.map(|entry| &entry.module),
                    input.trim(),
                    &error,
                )
                .map(|error| error.render(palette.mode()))
                .unwrap_or_else(|| invalid_input_with_cause(input, &error.render(palette.mode())))
            }
            _ => invalid_bare_input(input),
        };
    }
    let default_output = if let Some(name) = doc_parse(input) {
        cmd_doc(session, &name, palette)
    } else if let Ok(expr_src) = expression {
        match query_expr_for_repl(session, &expr_src) {
            Ok(result) => format!(
                "{}\n{}",
                render_expr_type(session, &expr_src, &result, palette),
                render_normal_form(&result, palette)
            ),
            Err(e) => render_expr_error(&e, palette),
        }
    } else {
        // `is_invalid` is false, so at least one kind matched; the only
        // way to reach here is a module-path-only input the `doc_parse` /
        // `expr_parse` pair both decline — route it to `:doc`, which
        // renders the module summary.
        cmd_doc(session, input.trim(), palette)
    };
    format!(
        "{default_output}\n{}",
        applicable_commands_footer(kinds, palette)
    )
}

/// The dim one-line footer advertising every command applicable to the
/// matched `kinds`, deduped — the bare-input twin of `:ls -v`'s
/// self-advertising trailer. Each command shows its full spelling
/// ([`display_spellings`]' lead form), the same presentation `:help`'s
/// primary column uses.
fn applicable_commands_footer(kinds: BareInputKinds, palette: Palette) -> String {
    let cmds: Vec<String> = applicable_commands(kinds)
        .into_iter()
        .map(|canonical| format!(":{}", display_spellings(canonical)[0]))
        .collect();
    super::highlight::dim(&format!("(also: {})", cmds.join("  ")), palette)
}

/// The bare-input message for input that matches no kind — neither a
/// name, an expression, nor a module path.
fn invalid_bare_input(input: &str) -> String {
    let trimmed = crate::diagnostic::printable(input.trim());
    format!("`{trimmed}` is not a name or a Kio expression — type `:help` for the command list")
}

fn invalid_input_with_cause(input: &str, cause: &str) -> String {
    format!("{}\n{cause}", invalid_bare_input(input))
}

/// `:doc` parser. Returns `Some(name)` for input that lexes as a bare
/// name — a single identifier, a dotted path, an operator symbol, or
/// a parenthesized operator — i.e. anything `:doc <name>` could
/// resolve. The parser does **not** check that the name resolves;
/// resolution failures land inside `:doc`'s own diagnostic ([`unresolved`]),
/// not in the dispatch step.
fn doc_parse(input: &str) -> Option<String> {
    match classify_input(input)? {
        InputKind::BareName(name) => Some(name),
        InputKind::Compound(_) => None,
    }
}

/// Decide expression routing with the active module's operator grammar.
/// Only a fully checked expression can be evaluated.
fn expr_parse(session: &Session, input: &str) -> Option<String> {
    expr_parse_result(session, input).ok()
}

fn expr_parse_result(session: &Session, input: &str) -> Result<String, Option<PromptSyntaxError>> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(None);
    }
    let session = session.expression_scope();
    let module = session.current().and_then(|key| session.module(key));
    crate::pass::parser::parse_prompt_expression(trimmed, module.map(|entry| &entry.module))
        .map(|_| trimmed.to_owned())
        .map_err(|error| Some(PromptSyntaxError::expression(trimmed, error)))
}

// ── :signature ──────────────────────────────────────────────────────────────

/// `:signature <name>` — print a named item's declaration header.
///
/// The header is the item's declaration line with no body — the same
/// artifact Kiodoc's `` [`@signature term`] `` directive embeds. For
/// a `fn` this is `fn name[type-params](value-params) -> Ret`; for a
/// `type` / `lit` / `op` the declaration is itself
/// header-shaped.
fn cmd_signature(session: &Session, name: &str, palette: Palette) -> String {
    signature_of(session, name, palette)
}

/// Resolve `name` and render its declaration header — the body of
/// both `:signature` and the bare-name shortcut. The header renderer
/// ([`crate::pretty::pretty_item_signature`]) is the same one behind
/// Kiodoc's `@signature` directive, so the three surfaces produce
/// identical output for the same selected declaration.
fn signature_of(session: &Session, name: &str, palette: Palette) -> String {
    let (session, name) = session.declarations_for(name);
    let Some(found) = resolve_declaration(session, name) else {
        return hint_for(unresolved(session, name), "signature", name);
    };
    if let Some(value) = session.binding(&found.module_path, &found.short_name) {
        return highlight(&value.signature, palette);
    }
    let header = found.doc_entry().map_or_else(
        || crate::pretty::pretty_item_signature(&found.selected_item()),
        |entry| entry.signature(),
    );
    highlight(&header, palette)
}

/// Render an expression query's residual normal form.
///
/// `:normalize <expr>` and the bare-compound-expression query both
/// print the **residual NF** — the value left after applying every reduction
/// the host-independent partial evaluator admits, the same reduction relation
/// `specs/formal/equiv.md` pins for `equiv`-discharge. Closed pure
/// expressions reduce to ground values (`()`, `42`, `"hi"`, …);
/// host items remain as opaque atoms; applications that can't be
/// reduced residualize as `callee(arg, …)`.
fn render_normal_form(result: &ExprQueryResult, palette: Palette) -> String {
    highlight(&result.rendered_value, palette)
}

/// Render an expression query's synthesized type, prefixed by the
/// expression as the user typed it.
fn render_expr_type(
    session: &Session,
    expr_src: &str,
    result: &ExprQueryResult,
    palette: Palette,
) -> String {
    let ty = session.displayed_type(&result.ty);
    let module = session
        .current()
        .and_then(|current| session.module(current))
        .map(|entry| &entry.module);
    let context =
        module.and_then(|module| crate::pass::parser::expression_parse_context(module).ok());
    let expression = crate::tokens::dump_repl_input(expr_src, 0, context.as_ref(), module)
        .map(|display| super::highlight::highlight_classified(expr_src, palette, &display.tokens))
        .unwrap_or_else(|_| expr_src.to_owned());
    format!("{} : {}", expression, highlight_type(&ty, palette))
}

fn brief(code: ProblemCode, message: &str) -> String {
    brief_colored(code, message, crate::diagnostic::ColorMode::Never)
}
fn brief_colored(code: ProblemCode, message: &str, color: crate::diagnostic::ColorMode) -> String {
    crate::diagnostic::summary("error", Some(code.keyword()), message, color)
}

pub(super) fn prompt_diagnostic(error: &crate::error::Error) -> String {
    brief(error.code(), &error.diagnostic().message)
}

/// Recovery reports may be presented on stdout or stderr. Only
/// decorate a known label at the start of a summary or in a location header.
/// The compiler has already determined the code and the command outcome.
pub(crate) fn present_error(text: String, palette: Palette) -> String {
    if palette == Palette::Plain {
        return text;
    }
    let Some((start, end)) = label_range(&text) else {
        return text;
    };
    format!(
        "{}{}{}",
        &text[..start],
        crate::diagnostic::style_fail(&text[start..end], crate::diagnostic::ColorMode::Always),
        &text[end..]
    )
}

fn label_range(text: &str) -> Option<(usize, usize)> {
    let first = text.lines().next()?;
    let start = first.find("error[")?;
    if start > 0 && !first[..start].ends_with(": ") {
        return None;
    }
    let code = start + "error[".len();
    let end = code + first[code..].find(']')?;
    ProblemCode::from_keyword(&first[code..end])?;
    Some((start, end + 1))
}

fn prompt_failure(text: String, palette: Palette) -> String {
    if label_range(&text).is_some() {
        return present_error(text, palette);
    }
    command_error(&text, palette)
}

pub(crate) fn command_error(text: &str, palette: Palette) -> String {
    let label = crate::diagnostic::style_fail("error", palette.mode());
    format!("{label}: {}", crate::diagnostic::printable(text))
}

/// Render a command-facing expression-query failure as a user-facing diagnostic.
pub(super) fn render_expr_error(err: &ReplExprQueryError, palette: Palette) -> String {
    let color = palette.mode();
    let brief = |code, message: &str| brief_colored(code, message, color);
    match err {
        ReplExprQueryError::Syntax(error) => error.render(color),
        ReplExprQueryError::Checked {
            code,
            message,
            signature,
        } => {
            let mut report = brief(*code, message);
            if let Some(header) = signature {
                report.push_str("\n  ");
                report.push_str(&highlight(&crate::diagnostic::printable(header), palette));
            }
            report
        }
        ReplExprQueryError::Totality(message) => brief(
            ProblemCode::TotalityError,
            &format!("compile-time evaluation failed its Totality check: {message}"),
        ),
        ReplExprQueryError::Query(ExprQueryError::NoCurrentModule) => {
            "no current module — `:enter <module-path>` loads one, \
             so expression queries with short names have something to resolve against"
                .to_owned()
        }
        ReplExprQueryError::Query(ExprQueryError::NoModuleSource) => {
            "the current module's source could not be read".to_owned()
        }
        ReplExprQueryError::Query(ExprQueryError::Syntax(msg)) => {
            brief(ProblemCode::ParseError, msg)
        }
        ReplExprQueryError::Query(ExprQueryError::TypeError(msg)) => {
            brief(ProblemCode::TypeError, msg)
        }
        ReplExprQueryError::Query(ExprQueryError::PackageError(msg)) => {
            format!("the package does not type-check: {msg}")
        }
    }
}

// ── :doc ────────────────────────────────────────────────────────────────────

/// `:doc <name>` — render a name's `///` doc-comment plus its
/// signature; or, when `name` is a loaded module's path,
/// render the module's summary (item count + import count + the
/// module's own `///` doc-comment, when present).
///
/// The doc-comment body runs through the same Kiodoc rewriter
/// `kio doc build` uses: `` [`@signature term`] ``,
/// `` [`@source term`] ``, and `` [`@type term`] `` directives expand
/// against the owning module's items, and `` [`name`] `` references
/// flatten to code spans. Names without a doc-comment show the
/// signature alone.
fn cmd_doc(session: &Session, name: &str, palette: Palette) -> String {
    let (session, name) = session.declarations_for(name);
    // Module-name takes precedence: `:doc op/main` on a loaded
    // module renders the module summary. A loaded module's path is
    // unambiguous — it can't simultaneously name an item.
    if let Some(module_path) = resolve_module_arg(session, name) {
        return doc_for_module(session, &module_path, palette);
    }

    let Some(found) = resolve_declaration(session, name) else {
        // Builtins imported through `import __intrinsics__;` or
        // `import __comptime__;` have no AST declaration, but they are
        // still real scoped bindings to query.
        if let Some(builtin) = resolve_builtin(session, name) {
            return doc_for_builtin(&builtin, palette);
        }
        // A compound-expression argument suggests the value views.
        return hint_for(unresolved(session, name), "doc", name);
    };

    let mut out = String::new();

    if let Some(value) = session.binding(&found.module_path, &found.short_name) {
        return highlight(&value.signature, palette);
    }
    // The doc-comment, rewritten and printed first.
    let selected_item = found.selected_item();
    let entry = found.doc_entry();
    if let Some(doc) = entry.as_ref().and_then(|entry| entry.doc()) {
        let raw = doc.lines.join("\n");
        let rendered = render_doc_prose(&raw, &found.module);
        out.push_str(&render_doc_for_terminal(
            &rendered.text,
            palette,
            Some(&found.module),
            &rendered.source_tokens,
        ));
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }

    // The signature, always.
    let sig = entry.map_or_else(
        || crate::pretty::pretty_item_signature(&selected_item),
        |entry| entry.signature(),
    );
    out.push_str(&highlight(&sig, palette));
    out
}

/// `:doc <builtin>` body — render a compiler-provided binding in
/// scope.
fn doc_for_builtin(builtin: &ResolvedBuiltin, palette: Palette) -> String {
    let mut out = match &builtin.via_module {
        Some(via_module) => format!(
            "`{}` is a {} in scope via `{}` in {}",
            builtin.doc.name,
            builtin_kind_label(builtin.doc.module),
            builtin.doc.module.import_line(),
            surface_module_path(via_module)
        ),
        None => format!(
            "`{}` is a compiler-provided builtin import",
            builtin.doc.name
        ),
    };
    out.push('\n');
    out.push_str(&highlight(
        &builtin.doc.signature.reference_line(builtin.doc.name),
        palette,
    ));
    out.push('\n');
    out.push_str(builtin.doc.summary);
    out
}

/// `:doc <module>` body — render a loaded module's summary.
///
/// Shape: the module's own `///` doc-comment (when present) first,
/// then a header line naming the module, then a count of declared
/// items and `import`-clause imports. The doc-comment is rewritten
/// through the same Kiodoc directive rewriter `:doc <item>` uses, so
/// references and signature-directives expand against the module's
/// own items.
fn doc_for_module(session: &Session, module_path: &str, palette: Palette) -> String {
    let Some(entry) = session.module(module_path) else {
        // Defensive — `resolve_module_arg` only returns paths whose
        // `session.module` lookup succeeds. If it doesn't, treat the
        // input as an unresolved name so the user sees the same
        // diagnostic shape.
        return unresolved(session, module_path);
    };
    let module = &entry.module;
    let mut out = String::new();

    // The module's own `///` doc-comment, rewritten and printed first.
    if let Some(doc) = &module.doc {
        let raw = doc.lines.join("\n");
        let rendered = render_doc_prose(&raw, module);
        out.push_str(&render_doc_for_terminal(
            &rendered.text,
            palette,
            Some(module),
            &rendered.source_tokens,
        ));
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push('\n');
    }

    // The module header.
    let _ = write!(
        out,
        "{}",
        highlight(
            &format!(
                "mod {}",
                surface_module_path(session.module_label(module_path))
            ),
            palette
        )
    );

    // Counts: declared items + `import`-clause imports. Plurals follow
    // the noun.
    let item_count: usize = module
        .items
        .iter()
        .map(|item| ls_item_lines(item, false).len())
        .sum();
    let use_count = module.imports.len();
    let items_noun = if item_count == 1 { "item" } else { "items" };
    let imports_noun = if use_count == 1 { "import" } else { "imports" };
    let _ = write!(
        out,
        "\n  {item_count} declared {items_noun}, {use_count} {imports_noun}"
    );

    out
}

/// Run a doc-comment body through the Kiodoc directive rewriter.
/// The `SymbolIndex` is empty (the REPL has no doc-site URL space),
/// so `` [`name`] `` references render as plain code spans and the
/// `@signature` / `@source` directives resolve against `module`'s
/// items.
fn render_doc_prose(
    prose: &str,
    module: &Module<Surface>,
) -> crate::kiodoc::render::rewrite::Rewritten {
    use crate::kiodoc::render::rewrite::rewrite_with_context;
    use crate::kiodoc::render::scope::ModuleScope;
    use crate::kiodoc::render::site::SymbolIndex;

    let scope = ModuleScope::from_module(module.clone());
    let index = SymbolIndex::default();
    rewrite_with_context(
        prose,
        "",
        ".md",
        &index,
        &scope,
        &std::collections::HashSet::new(),
    )
}

/// Lightly adapt rewritten Markdown for a terminal: highlight the
/// bodies of ` ```kio ` fenced blocks, and drop Markdown link
/// syntax around code spans so `` [`name`](url) `` reads as
/// `` `name` ``. Non-fence prose is emitted as-is.
fn render_doc_for_terminal(
    markdown: &str,
    palette: Palette,
    module: Option<&Module<Surface>>,
    source_tokens: &std::collections::HashMap<u32, Vec<crate::tokens::ClassifiedToken>>,
) -> String {
    let mut out = String::new();
    let module_source = module.map(crate::pretty::pretty_module);
    let mut self_harness = false;
    let mut in_kio_fence = false;
    let mut fence_buf = String::new();
    let mut offset = 0;
    let mut fence_start = 0;
    for raw_line in markdown.split_inclusive('\n') {
        let line_start = offset;
        offset += raw_line.len();
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();
        if !in_kio_fence && (trimmed == "```kio" || trimmed.starts_with("```kio ")) {
            in_kio_fence = true;
            fence_start = line_start as u32;
            self_harness =
                crate::doc_markup::generated::self_harness_info(trimmed.trim_start_matches("```"));
            fence_buf.clear();
            continue;
        }
        if in_kio_fence && trimmed == "```" {
            in_kio_fence = false;
            // Highlight and indent the captured fence body.
            let tokens = source_tokens.get(&fence_start).cloned().unwrap_or_else(|| {
                crate::tokens::dump_doc_code_with_module(
                    &fence_buf,
                    self_harness,
                    module_source.as_deref(),
                )
            });
            let highlighted = super::highlight::highlight_classified(&fence_buf, palette, &tokens);
            for body_line in highlighted.lines() {
                let _ = writeln!(out, "    {body_line}");
            }
            continue;
        }
        if in_kio_fence {
            fence_buf.push_str(line);
            fence_buf.push('\n');
            continue;
        }
        // Plain prose line — flatten `[`x`](url)` → `` `x` ``.
        let _ = writeln!(out, "{}", flatten_doc_links(line));
    }
    // An unterminated fence (malformed doc-comment): emit what we have.
    if in_kio_fence {
        for body_line in fence_buf.lines() {
            let _ = writeln!(out, "    {}", highlight(body_line, palette));
        }
    }
    // Trim a trailing newline so the caller controls spacing.
    while out.ends_with('\n') {
        out.pop();
    }
    out
}

/// Replace Markdown links whose text is a code span — `` [`x`](url) ``
/// — with the bare code span `` `x` ``. The REPL has no clickable
/// links; the code span is the useful part.
fn flatten_doc_links(line: &str) -> String {
    let mut out = String::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Look for `[` `` ` `` … `` ` `` `]` `(` … `)`.
        if bytes[i] == b'['
            && let Some((text, consumed)) = parse_code_link(&line[i..])
        {
            out.push('`');
            out.push_str(&text);
            out.push('`');
            i += consumed;
            continue;
        }
        let ch = line[i..].chars().next().expect("char boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Parse a `` [`text`](url) `` form at the start of `s`. Returns the
/// code-span text and the total bytes consumed.
fn parse_code_link(s: &str) -> Option<(String, usize)> {
    let b = s.as_bytes();
    if b.len() < 5 || b[0] != b'[' || b[1] != b'`' {
        return None;
    }
    let mut j = 2;
    while j < b.len() && b[j] != b'`' && b[j] != b'\n' {
        j += 1;
    }
    if j >= b.len() || b[j] != b'`' {
        return None;
    }
    let text = s[2..j].to_owned();
    // Expect `]` `(` … `)`.
    if j + 2 >= b.len() || b[j + 1] != b']' || b[j + 2] != b'(' {
        return None;
    }
    let mut k = j + 3;
    while k < b.len() && b[k] != b')' && b[k] != b'\n' {
        k += 1;
    }
    if k >= b.len() || b[k] != b')' {
        return None;
    }
    Some((text, k + 1))
}

// ── :source ─────────────────────────────────────────────────────────────────

/// A request to inspect original text. Keep terminal I/O outside the
/// shared prompt. A suspended definition has text but no checked path.
#[cfg(feature = "repl")]
#[derive(Debug)]
pub(crate) struct ViewTarget {
    pub name: String,
    pub path: Option<std::path::PathBuf>,
    pub text: String,
    pub offset: usize,
    pub scratch: bool,
}

#[cfg(feature = "repl")]
impl ViewTarget {
    fn open(self) -> Outcome {
        Outcome {
            view: Some(self),
            ..Outcome::say(String::new())
        }
    }
}

#[cfg(feature = "repl")]
fn cmd_view(session: &Session, name: &str) -> Outcome {
    let (session, name) = session.declarations_for(name);
    let Some(found) = resolve_declaration(session, name) else {
        return Outcome::say(hint_for(unresolved(session, name), "view", name));
    };
    let span = found
        .name_span(session)
        .unwrap_or_else(|| found.selected_item().span());
    let scratch = session.is_scratch(&found.module_path);
    let location = if scratch {
        session
            .inputs
            .as_ref()
            .and_then(|i| i.first_written(span).map(|offset| (i.text.clone(), offset)))
    } else {
        session
            .analysis()
            .and_then(|a| a.sources.get(&found.file_path))
            .map(|s| (s.clone(), span.start as usize))
    };
    let Some((text, offset)) = location else {
        return Outcome::say(format!(
            "No source location for {name} in the checked program."
        ));
    };
    ViewTarget {
        name: session.module_label(&found.module_path).to_owned(),
        path: Some(found.file_path),
        text,
        offset,
        scratch,
    }
    .open()
}

/// `:source <name>` — print the canonical (`kio fmt`) form of an
/// item, prefixed by any comment block immediately above the
/// declaration.
///
/// The item body itself is the pretty-printed canonical form (the
/// same `kio fmt` output Kiodoc's `` [`@source term`] `` directive
/// embeds). The prefix is whatever contiguous run of `//` and `///`
/// comment lines sits directly above the declaration on disk —
/// sliced from the source file, not pretty-printed, so it survives
/// formatter rewrites the AST throws away. The run stops at the
/// first blank line above the comment block (and at the start of
/// the file).
///
/// Block comments are not part of Kio's surface syntax (see
/// `specs/language.md` § Comments) — the walker is line-comment
/// only by design.
fn cmd_source(session: &Session, name: &str, palette: Palette) -> String {
    let (session, name) = session.declarations_for(name);
    // `:source` is one of the named-item query trio (`:signature` /
    // `:source` / `:t`, specs/cli.md § `kio repl`), so it resolves an
    // operator token to its `op` declaration the same way `:signature`
    // does — `resolve_name` keys on declared item names and misses an
    // operator binding, which has no declared *name*.
    let Some(mut found) = resolve_declaration(session, name) else {
        // A compound-expression argument suggests the value views.
        return hint_for(unresolved(session, name), "source", name);
    };
    if let Some(value) = session.binding(&found.module_path, &found.short_name) {
        return highlight(&value.statement, palette);
    }
    let offset = found.selected_item().span().start;
    let index = found
        .module
        .items
        .iter()
        .position(|item| item.span() == found.item.span());
    let module = session
        .original_scratch
        .as_ref()
        .filter(|_| session.is_scratch(&found.module_path))
        .unwrap_or(&found.module);
    if let Some(index) = index {
        found.item = module.items[index].clone();
    }
    let selected_item = found.selected_item();
    let body = found.doc_entry().map_or_else(
        || crate::pretty::pretty_item_source(&selected_item),
        |entry| entry.source(),
    );
    // Pull the source text for the file and slice out the run of
    // comment lines immediately preceding the declaration. The
    // session caches each loaded module's source in
    // `analysis.sources`; a cache miss falls back to body-only.
    let prefix = session
        .source_of(&found.file_path)
        .map(|src| preceding_comment_block(src, offset as usize))
        .unwrap_or_default();
    let rendered = if palette == Palette::plain() {
        body
    } else if let Some(index) = index
        && let Ok(tokens) = crate::tokens::dump_item_source(module, index, &body)
    {
        super::highlight::highlight_classified(&body, palette, &tokens)
    } else {
        highlight(&body, palette)
    };
    if prefix.is_empty() {
        rendered
    } else {
        format!("{}\n{rendered}", highlight(&prefix, palette))
    }
}

/// Slice the contiguous run of `//` and `///` comment lines
/// immediately above the byte offset `item_start` in `source`,
/// stopping at the first blank line above the comment block. Returns
/// the empty string when no comments precede the item (or when the
/// comment block is separated from the item by a blank line).
///
/// The implementation walks the bytes preceding `item_start` line by
/// line backward; each line is either a comment (kept), a blank line
/// (terminates the comment block), or any other code (terminates).
/// Mixed `//` + `///` runs are kept together.
fn preceding_comment_block(source: &str, item_start: usize) -> String {
    let item_start = item_start.min(source.len());
    // Walk back to the previous newline so we start from the start
    // of the line above the item's first non-trivia token.
    let mut cursor = source[..item_start].rfind('\n').unwrap_or(0);
    if cursor == 0 && item_start == 0 {
        return String::new();
    }
    // `lines` accumulates the comment lines we want to keep, in
    // **reverse** order — the topmost line ends up last; we reverse
    // at the end. Each entry is the line text *without* its trailing
    // `\n` so the join is consistent.
    let mut lines: Vec<&str> = Vec::new();
    loop {
        // `cursor` points at a `\n` (or 0 if at file start).
        let line_end = cursor;
        let line_start = source[..line_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = &source[line_start..line_end];
        let trimmed = line.trim_start();
        if trimmed.is_empty() {
            // A blank line terminates the comment block — comments
            // separated by a blank line are NOT included.
            break;
        }
        if trimmed.starts_with("//") {
            lines.push(line);
        } else {
            // A non-comment, non-blank line terminates the block (we
            // hit code, the previous item, the module header, …).
            break;
        }
        // Move to the previous line. `line_start == 0` means this was
        // the file's first line — done.
        if line_start == 0 {
            break;
        }
        cursor = line_start - 1;
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.reverse();
    lines.join("\n")
}

// ── :ls ─────────────────────────────────────────────────────────────────────

/// List the current scope, an imported alias or a saved module. Reading a
/// module from the snapshot does not add its names to the caller's scope.
fn cmd_ls(session: &Session, arg: Option<&str>, verbose: bool, palette: Palette) -> String {
    let module_path = match arg {
        None => match session.current() {
            Some(current) => current.to_owned(),
            None => {
                return "no current module — use :enter <module-path> to inspect one".to_owned();
            }
        },
        Some(name) => {
            let key = resolve_module_arg(session, name).unwrap_or_else(|| module_arg_to_key(name));
            if session.is_scratch(&key) && name == key {
                return format!("no regular module `{name}`");
            }
            key
        }
    };
    let arg = arg.unwrap_or(&module_path);
    let surface = session.module_label(&module_path);
    let parsed;
    let module = match session.module(&module_path) {
        Some(entry) => &entry.module,
        None => match session.parse_saved_module(&module_path) {
            Ok(entry) => {
                parsed = entry.module;
                &parsed
            }
            Err(message) => return hint_for(message, "ls", arg),
        },
    };
    let local = session
        .helpers()
        .filter(|_| session.current() == Some(&module_path));
    if module.items.is_empty() && local.is_none() {
        return format!("mod `{surface}` declares no items");
    }
    let mut out = format!("{}:", highlight(surface, palette));
    for item in &module.items {
        for line in listed_lines(session, &module_path, item, verbose) {
            let _ = write!(out, "\n  {}", highlight(&line, palette));
        }
    }
    if let Some(local) = local {
        append_helpers(local, &mut out, verbose, palette);
    }
    if !verbose && terse_elides_a_signature(&module.items) {
        let _ = write!(out, "\n{}", verbose_footer(palette));
    }
    out
}

fn append_helpers(local: &Session, out: &mut String, verbose: bool, palette: Palette) {
    let key = local.current().expect("a prompt module");
    let entry = local.module(key).expect("a checked prompt");
    let _ = write!(out, "\n  added at the prompt:");
    for item in &entry.module.items {
        for line in listed_lines(local, key, item, verbose) {
            let _ = write!(out, "\n    {}", highlight(&line, palette));
        }
    }
}

fn listed_lines(
    session: &Session,
    module: &str,
    item: &Item<Surface>,
    verbose: bool,
) -> Vec<String> {
    if let Item::FnDef(f) = item
        && let Some(value) = session.binding(module, &f.name)
    {
        return vec![if verbose {
            value.signature.clone()
        } else {
            format!("let {}", f.name)
        }];
    }
    ls_item_lines(item, verbose)
}

/// `:ls` / `:scope` lines for an item.
///
/// In **terse** mode (the default) a value- or type-level item renders
/// as its keyword + name (`fn view`, `type T`) — enough to see what
/// is declared without the full signature. In **verbose** mode
/// (`:ls -v`) the same arms route through
/// [`crate::pretty::pretty_item_signature`], so `fn view` becomes
/// `fn view[S][A](…) -> A`. Fixed and variadic operators follow the same split:
/// terse mode shows their canonical declaration name, while verbose mode
/// also shows the callable clauses.
///
/// Compact declarations list their ordinary type names in terse mode and
/// retain the complete written declaration in verbose mode.
fn ls_item_lines(item: &Item<Surface>, verbose: bool) -> Vec<String> {
    // An `op` follows the same terse/verbose split as the rest: terse
    // shows the operator's complete grammar (`op _ + _`), verbose the full
    // declaration pattern (`op _ + _ { impl add; };`).
    match item {
        Item::Op(o, _) => {
            if verbose {
                return vec![crate::pretty::pretty_item_signature(&Item::Op(
                    o.clone(),
                    (),
                ))];
            }
            let vis = crate::pretty::pretty_visibility(&o.vis);
            return vec![format!("{vis}{}", crate::pass::parser::op_name(&o.body))];
        }
        Item::VariadicOperator(f, _) => {
            if verbose {
                return vec![crate::pretty::pretty_item_signature(
                    &Item::VariadicOperator(f.clone(), ()),
                )];
            }
            let vis = crate::pretty::pretty_visibility(&f.vis);
            return vec![format!("{vis}{}", crate::pass::parser::variadic_name(f))];
        }
        Item::RecGroup(g, _) => {
            return g
                .members
                .iter()
                .map(|f| {
                    if verbose {
                        crate::pretty::pretty_item_signature(&Item::FnDef(f.clone().into_impure()))
                    } else {
                        let vis = if f.vis.is_pub() { "pub fn" } else { "fn" };
                        format!("{vis} {}", f.name)
                    }
                })
                .collect();
        }
        Item::TypeRecGroup(group) => {
            if verbose {
                return vec![crate::pretty::pretty_item_signature(item)];
            }
            return group
                .members
                .iter()
                .flat_map(|member| match member {
                    crate::ast::TypeRecMember::TypeAlias(alias) => {
                        vec![format!("type {}", alias.name)]
                    }
                    crate::ast::TypeRecMember::Newtype(newtype) => {
                        let vis = if newtype.vis.is_pub() {
                            "pub type"
                        } else {
                            "type"
                        };
                        vec![format!("{vis} {}", newtype.name)]
                    }
                    crate::ast::TypeRecMember::Labels(labels, _) => nominal_type_lines(labels),
                })
                .collect();
        }
        Item::Labels(labels, _) => {
            return if verbose {
                vec![crate::pretty::pretty_item_signature(item)]
            } else {
                nominal_type_lines(labels)
            };
        }
        _ => {}
    }
    // An `equiv` is named by its body, not a signature, so it stays
    // `equiv <name>` in both modes — there is no header form to expand.
    if verbose && !matches!(item, Item::Equiv(_, _)) {
        return vec![crate::pretty::pretty_item_signature(item)];
    }
    match item {
        Item::FnDef(f) => {
            let vis = if f.vis.is_pub() { "pub fn" } else { "fn" };
            vec![format!("{vis} {}", f.name)]
        }
        Item::RecGroup(_, _) => unreachable!("RecGroup handled before the verbose split"),
        Item::TypeRecGroup(_) => {
            unreachable!("TypeRecGroup handled before the verbose split")
        }
        Item::Newtype(n) => {
            let vis = if n.vis.is_pub() { "pub type" } else { "type" };
            vec![format!("{vis} {}", n.name)]
        }
        Item::TypeAlias(a) => vec![format!("type {}", a.name)],
        Item::LiteralAlias(l, _) => vec![format!("lit {}", l.name)],
        Item::Labels(_, _) => unreachable!("compact declarations handled before the verbose split"),

        Item::Equiv(e, _) => vec![format!("equiv {}", e.name)],
        Item::Macro(s, _) => {
            let vis = if s.vis.is_pub() { "pub macro" } else { "macro" };
            vec![format!("{vis} {}", s.name)]
        }
        Item::HostType(h) => vec![format!("host type {}", h.name)],
        Item::HostFn(h) => vec![format!("host fn {}", h.name)],
        // Operators and compact declarations are handled above.
        Item::Op(_, _) => unreachable!("Op handled before the verbose split"),
        Item::VariadicOperator(_, _) => unreachable!("Fold handled before the verbose split"),
    }
}

/// List each declared type in source order, beginning with a named compact owner.
fn nominal_type_lines(labels: &crate::ast::Labels<Surface>) -> Vec<String> {
    let prefix = crate::pretty::pretty_visibility(&labels.vis);
    labels
        .type_alias_name
        .iter()
        .chain(labels.entries.iter().map(|entry| &entry.name))
        .map(|name| format!("{prefix}type {name}"))
        .collect()
}

/// Whether a **terse** listing of `items` elided any item's full
/// signature — true when some item's terse form drops detail its
/// verbose form would show. Drives the self-advertising `-v` footer:
/// the trailer only earns its place when `-v` would actually add
/// something. An `equiv` renders identically in both modes.
fn terse_elides_a_signature(items: &[Item<Surface>]) -> bool {
    items.iter().any(|it| match it {
        // `Op` now follows the terse/verbose split — terse shows the
        // name, `-v` the full declaration pattern — so it elides a
        // signature in terse mode like a function or type declaration.
        Item::FnDef(_)
        | Item::RecGroup(_, _)
        | Item::TypeRecGroup(_)
        | Item::Newtype(_)
        | Item::TypeAlias(_)
        | Item::LiteralAlias(_, _)
        | Item::Macro(_, _)
        | Item::Op(_, _)
        | Item::VariadicOperator(_, _)
        | Item::HostType(_)
        | Item::HostFn(_) => true,
        Item::Labels(_, _) => true,
        // An `equiv` has no header form distinct from its body.
        Item::Equiv(_, _) => false,
    })
}

/// The dim self-advertising trailer pointing at `:ls -v`, appended to a
/// terse listing that elided a signature. Suppressed when `-v` is
/// already in effect — there is nothing more to show.
fn verbose_footer(palette: Palette) -> String {
    super::highlight::dim("(… :ls -v for full signatures)", palette)
}

// ── :mods ───────────────────────────────────────────────────────────────────

/// `:mods` — list loaded modules in load order. The current module
/// is marked `*`; an implicit module shows its explicit referent.
fn cmd_mods(session: &Session) -> String {
    if session.is_empty() {
        return "no modules loaded — use `:enter <module-path>` to inspect one".to_owned();
    }
    let current = session.current();
    let mut out = String::new();
    for (i, m) in session.modules_in_load_order().iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let marker = if Some(m.path.as_str()) == current {
            "* "
        } else {
            "  "
        };
        let path = surface_module_path(&m.path);
        match &m.kind {
            super::session::LoadKind::Explicit => {
                let _ = write!(out, "{marker}{path}");
            }
            super::session::LoadKind::Implicit { via } => {
                let _ = write!(out, "{marker}{path} (via {})", surface_module_path(via));
            }
        }
    }
    out
}

// ── :packages ─────────────────────────────────────────────────────────────────

/// `:packages [<package-name>]` — a read-only view of the directory
/// tree's `*.pkg.kio` package files.
///
/// Packages depend on modules, not the other way around: a package
/// file is **optional** and never gates the REPL or the module load
/// path. This command exposes them as a parallel surface to `:mods`
/// without touching the loaded-module set — it walks the directory for
/// `*.pkg.kio` files and parses the named one on demand.
///
/// - No argument → list every `*.pkg.kio` file under the directory
///   root: its package name (the `.pkg.kio` stem) and the relative
///   directory it lives in.
/// - A package name → parse that package file and render its contract:
///   the package name and the `bridge { … }` globs selecting the
///   modules whose `pub` items form the host contract surface.
fn cmd_packages(session: &Session, arg: Option<&str>, palette: Palette) -> String {
    let found = discover_package_files(session);
    match arg {
        None => list_package_files(session.package_root(), &found, palette),
        Some(name) => view_package(session, &found, name.trim(), palette),
    }
}

/// One discovered `*.pkg.kio` file: its package name (the stem) and its
/// source path.
struct DiscoveredPackage {
    /// The `.pkg.kio` stem — the name a user passes to `:packages`.
    stem: String,
    /// The path to the `*.pkg.kio` file in the session's source provider.
    path: PathBuf,
}

/// Walk the current package root for `*.pkg.kio` files, sorted by stem.
/// Read-only and independent of the module load path. Complete in-memory
/// sessions use their source overlay as the virtual filesystem; disk-backed
/// sessions walk the real directory tree.
fn discover_package_files(session: &Session) -> Vec<DiscoveredPackage> {
    let mut out: Vec<DiscoveredPackage> = Vec::new();
    let root = session.package_root();
    if session.source_overlay().is_complete_for(root) {
        for path in session.source_overlay().paths_under(root) {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Some(stem) = crate::file_kind::package_stem(name)
            {
                out.push(DiscoveredPackage {
                    stem: stem.to_owned(),
                    path: path.to_owned(),
                });
            }
        }
    } else {
        collect_package_files(root, &mut out);
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem).then_with(|| a.path.cmp(&b.path)));
    out
}

fn collect_package_files(dir: &Path, out: &mut Vec<DiscoveredPackage>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_package_files(&path, out);
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && let Some(stem) = crate::file_kind::package_stem(name)
        {
            out.push(DiscoveredPackage {
                stem: stem.to_owned(),
                path: path.clone(),
            });
        }
    }
}

/// `:packages` with no argument — list the discovered package files.
fn list_package_files(root: &Path, found: &[DiscoveredPackage], palette: Palette) -> String {
    if found.is_empty() {
        return "no `*.pkg.kio` packages in this directory tree".to_owned();
    }
    let mut out = String::new();
    for (i, pkg) in found.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // The directory the package file lives in, relative to the
        // root, for orientation. The root itself shows as `.`.
        let rel_dir = pkg
            .path
            .parent()
            .and_then(|parent| parent.strip_prefix(root).ok())
            .map(|rel| {
                if rel.as_os_str().is_empty() {
                    ".".to_owned()
                } else {
                    rel.display().to_string()
                }
            })
            .unwrap_or_else(|| ".".to_owned());
        let _ = write!(
            out,
            "{}  {}",
            highlight(&pkg.stem, palette),
            dim_path(&rel_dir, palette)
        );
    }
    out
}

/// The relative-directory annotation in the `:packages` listing,
/// de-emphasised so the package name reads as the primary column.
fn dim_path(rel_dir: &str, palette: Palette) -> String {
    super::highlight::dim(&format!("({rel_dir})"), palette)
}

/// `:packages <name>` — parse and render one package file's contract.
fn view_package(
    session: &Session,
    found: &[DiscoveredPackage],
    name: &str,
    palette: Palette,
) -> String {
    let Some(pkg) = found.iter().find(|p| p.stem == name) else {
        let mut msg = format!("no package `{name}` in this directory tree");
        if !found.is_empty() {
            let names: Vec<&str> = found.iter().map(|p| p.stem.as_str()).collect();
            let _ = write!(msg, "\n  packages: {}", names.join(", "));
        }
        return msg;
    };
    let source = match session.source_overlay().read(&pkg.path) {
        Ok(s) => s,
        Err(e) => {
            return format!("cannot read `{}`: {e}", pkg.path.display());
        }
    };
    let package_file = match crate::pass::parser::parse_package_file(&source, Some(&pkg.stem)) {
        Ok(p) => p,
        Err(e) => {
            let (_, msg) = e.diag();
            return format!("pkg `{name}` failed to parse: {msg}");
        }
    };
    render_package(&package_file, palette)
}

/// Render a parsed package file's contract: the package name and the
/// `bridge { … }` glob list selecting the modules whose `pub` items
/// form the host contract surface. Read-only — it inspects the parsed
/// [`crate::ast::PackageFile`], never the module load path.
fn render_package(package: &crate::ast::PackageFile<Surface>, palette: Palette) -> String {
    use crate::ast::BridgeGlobSegment;

    let mut out = highlight(&format!("pkg {}", package.name), palette);

    if let Some(bridge) = &package.bridge {
        let _ = write!(out, "\n{}", section_header("bridge", palette));
        for glob in &bridge.globs {
            let text = glob
                .segments
                .iter()
                .map(|s| match s {
                    BridgeGlobSegment::Literal(name) => name.as_str(),
                    BridgeGlobSegment::Star => "*",
                    BridgeGlobSegment::DoubleStar => "**",
                })
                .collect::<Vec<_>>()
                .join("/");
            let _ = write!(out, "\n  {}", highlight(&text, palette));
        }
    }

    out
}

/// The dim section header in a `:packages <name>` view.
fn section_header(label: &str, palette: Palette) -> String {
    super::highlight::dim(&format!("{label}:"), palette)
}

// ── :scope ──────────────────────────────────────────────────────────────────

/// `:scope` — list everything in the current module's scope.
///
/// Six sections, in order, each suppressed when empty:
///
/// 1. **declared items** — `fn` / `type` / `lit` / `op` /
///    `equiv` declarations the current module body contains.
/// 2. **imported names** — names brought in via `import` clauses, grouped
///    by source module. Both selective (`import m {fn a; fn b}`) and
///    qualified (`import m as alias;`) clauses contribute.
/// 3. **operator bindings** — module-local `op` declarations expressed
///    by their complete tagged grammar (`op _ + _`, `op _ ? _ : __`).
/// 4. **module aliases** — qualified `import` aliases bound by the
///    current module (`import m as alias;`).
/// 5. **intrinsics** — whether `import __intrinsics__;` brought the eight
///    value intrinsics into scope.
/// 6. **comptime** — whether `import __comptime__;` brought the
///    compile-time helper surface into scope.
///
/// With no current module the command prints the same diagnostic the
/// other current-module-bearing commands use. `verbose` (`-v`) requests
/// full signatures where available, the same flag `:ls` honours; the
/// terse default appends the same `-v` trailer when it elided a signature.
fn cmd_scope(session: &Session, verbose: bool, palette: Palette) -> String {
    let Some(current) = session.current() else {
        return "no current module — `:enter <module-path>` loads one".to_owned();
    };
    let Some(entry) = session.module(current) else {
        return format!("mod `{}` is not loaded", surface_module_path(current));
    };
    let module = &entry.module;
    let mut out = format!(
        "scope of {}:",
        highlight(session.module_label(current), palette)
    );

    // (1) Declared items — `fn` / `type` / `lit` / `op` /
    // `equiv` declarations the module body contains.
    let mut declared_lines: Vec<String> = Vec::new();
    for item in &module.items {
        declared_lines.extend(listed_lines(session, current, item, verbose));
    }
    if !declared_lines.is_empty() {
        let _ = write!(out, "\n  declared:");
        for line in &declared_lines {
            let _ = write!(out, "\n    {}", highlight(line, palette));
        }
    }

    if let Some(local) = session.helpers() {
        append_helpers(local, &mut out, verbose, palette);
    }

    // Keep imports separate by origin, including when a file and a
    // temporary selection bring in names from the same provider.
    let mut selections = std::collections::BTreeMap::<_, Vec<_>>::new();
    for (index, import) in module.imports.iter().enumerate() {
        if let ImportKind::Selective { items, from } = &import.kind {
            let key = (module_path_key(from), session.import_origin(current, index));
            for item in items {
                let displayed = item
                    .as_local_name()
                    .map(str::to_owned)
                    .unwrap_or_else(|| crate::pretty::import_item_display(item));
                selections.entry(key.clone()).or_default().push(displayed);
            }
        }
    }
    if !selections.is_empty() {
        out.push_str("\n  imported:");
        for ((from, origin), names) in selections {
            let _ = write!(
                out,
                "\n    from {}: {} {origin}",
                highlight(session.module_label(&from), palette),
                names.join(", ")
            );
        }
    }

    // (3) Operator bindings — module-local `op` declarations, indexed
    // by the complete tagged grammar used in imports and named-item queries.
    // This one-line index includes fixed and variadic operators; the
    // `declared:` listing also shows their callable clauses under `-v`.
    let mut op_lines: Vec<String> = Vec::new();
    for item in &module.items {
        match item {
            Item::Op(o, _) => op_lines.push(crate::pass::parser::op_name(&o.body)),
            Item::VariadicOperator(o, _) => op_lines.push(crate::pass::parser::variadic_name(o)),
            _ => {}
        }
    }
    if !op_lines.is_empty() {
        let _ = write!(out, "\n  operators: {}", op_lines.join(", "));
    }

    // (4) Module aliases — `import m as alias;`.
    let mut alias_lines: Vec<String> = Vec::new();
    for (i, u) in module.imports.iter().enumerate() {
        if let ImportKind::Qualified { path, alias, .. } = &u.kind {
            let origin = session.import_origin(current, i);
            alias_lines.push(format!(
                "{alias} -> {} {origin}",
                session.module_label(&module_path_key(path))
            ));
        }
    }
    if !alias_lines.is_empty() {
        out.push_str("\n  module aliases:");
        for line in &alias_lines {
            let _ = write!(out, "\n    {}", highlight(line, palette));
        }
    }

    for (name, kind) in [
        ("intrinsics", ImportKind::Intrinsics),
        ("comptime", ImportKind::Comptime),
    ] {
        let _ = write!(out, "\n  {name}: ");
        if let Some(index) = module.imports.iter().position(|u| u.kind == kind) {
            let _ = write!(out, "in scope {}", session.import_origin(current, index));
        } else {
            out.push_str("not in scope");
        }
    }

    if !verbose && terse_elides_a_signature(&module.items) {
        let _ = write!(out, "\n{}", verbose_footer(palette));
    }

    out
}

// ── :which ──────────────────────────────────────────────────────────────────

/// `:which <name>` — report which loaded module declares `name`, as
/// an FQN. A bare name is searched across every loaded module's
/// declared items, whether `pub`-exported or private.
fn cmd_which(session: &Session, name: &str) -> String {
    let mut hits: Vec<String> = Vec::new();
    if let Ok((provider, selector)) = declaration_query(name) {
        if provider.is_some() {
            let (scope, selected) = session.declarations_for(name);
            if let Some(found) = resolve_declaration(scope, selected) {
                hits.push(qualified_selector(
                    scope.module_label(&found.module_path),
                    &found.short_name,
                ));
            }
        } else {
            for (scope, modules) in session.reference_scopes() {
                for m in modules {
                    if let Some(found) = declaration_in(scope, &m.path, &selector) {
                        hits.push(found.display_name);
                    }
                }
            }
        }
    }
    if !hits.is_empty() {
        return match hits.len() {
            1 => hits.into_iter().next().expect("len checked"),
            _ => format!(
                "`{name}` is declared by several modules:\n  {}",
                hits.join("\n  ")
            ),
        };
    }
    // No declared item — try compiler-provided builtin bindings.
    if let Some(builtin) = resolve_builtin(session, name) {
        return which_for_builtin(&builtin);
    }
    hint_for(
        format!("no loaded module declares `{name}` — `:mods` lists loaded modules"),
        "which",
        name,
    )
}

// ── :refs ───────────────────────────────────────────────────────────────────

/// `:refs <name>` — list every place `name` is referenced across
/// loaded modules: call sites, type-position uses, and `import` lines.
///
/// The scan runs the [`crate::tokens`] classifier — the same
/// token walk `:source` highlighting and the LSP semantic-tokens
/// provider use — over each loaded module's source, and reports
/// matching name-bearing tokens, filtered by their resolved declaration.
/// Erased declarations use parsed source occurrences and
/// their written binding identity. Operators retain their pre-folding grammar and explicit
/// provider, independently of the implementation callable. References are reported as
/// `module-path:line:col  in <kind> <name>`, where the trailing
/// label names the enclosing top-level item (or the module, for a
/// reference outside every item — typically an `import`-clause name).
fn cmd_refs(session: &Session, name: &str) -> String {
    use crate::tokens::{TokenKind, dump_with_module};

    let Ok((_, selector)) = declaration_query(name) else {
        return hint_for(
            format!("no references to `{name}` in loaded modules"),
            "refs",
            name,
        );
    };
    let found = resolve_declaration(session, name);
    if let ImportItem::OperatorPattern { grammar, .. } = &selector {
        return cmd_operator_refs(session, name, found.as_ref(), grammar);
    }
    let short = selector_name(&selector);
    let short = short.as_str();
    let Some(found) = found else {
        return format!("no references to `{name}` in loaded modules");
    };
    if !found.has_typed_identity() {
        return cmd_source_refs(session, name, &selector, &found);
    }
    let mut hits: Vec<RefHit> = Vec::new();
    for (i, (session, modules)) in session.reference_scopes().enumerate() {
        let primary = i == 0;
        let index = session.analysis().map(|analysis| &analysis.position_index);
        let target = (|| {
            let index = index?;
            let selected;
            let target = if primary {
                &found
            } else {
                let query = qualified_selector(&found.module_path, &found.short_name);
                let (_, selector) = declaration_query(&query).ok()?;
                selected = declaration_in(session, &found.module_path, &selector)?;
                &selected
            };
            let binder = index.binder_at(&found.module_path, target.name_span(session)?)?;
            index.semantic_declaration_site(&found.module_path, binder)
        })();
        if index.is_some() && target.is_none() && !primary {
            continue;
        }
        if index.is_some() {
            assert!(
                target.is_some(),
                "checked declaration `{name}` has a source binder identity"
            );
        }
        for m in modules {
            let Some(source) = session.source_of(&m.file_path) else {
                continue;
            };
            let checked = reference_module(session, m, source);
            let Ok(tokens) = dump_with_module(source, &checked) else {
                continue;
            };
            for tok in tokens {
                // Only name-bearing token kinds count as references.
                let counts = matches!(
                    tok.kind,
                    TokenKind::Identifier
                        | TokenKind::EntityNameFunction
                        | TokenKind::EntityNameFunctionReference
                        | TokenKind::EntityNameType
                        | TokenKind::EntityNameModule
                        | TokenKind::VariableParameter
                );
                if !counts {
                    continue;
                }
                let start = tok.span.start as usize;
                let end = (tok.span.end as usize).min(source.len());
                if start > end {
                    continue;
                }
                if let (Some(index), Some(target)) = (index, target) {
                    let same_identity = index.binders_iter().any(|((module, span), binder)| {
                        module == &m.path
                            && span.start <= tok.span.start
                            && tok.span.end <= span.end
                            && index.semantic_declaration_site(module, binder) == Some(target)
                    });
                    let selected_import = checked.imports.iter().any(|import| {
                    matches!(&import.kind, ImportKind::Selective { from, items }
                        if module_path_key(from) == found.module_path
                        && items.iter().any(|item| selector_name(item) == found.short_name
                            && (import_item_span(item).start <= tok.span.start && tok.span.end <= import_item_span(item).end
                                || item.as_local_name_with_span().is_some_and(|(_, span)| span == tok.span))))
                });
                    if !same_identity && !selected_import {
                        continue;
                    }
                } else if &source[start..end] != short {
                    continue;
                }
                hits.extend(RefHit::at(session, m, source, tok.span.start));
            }
        }
    }
    render_refs(hits, short, name)
}

// Name lookup hides the helpers that evaluate grouped initializers. A
// reference walk needs the expressions inside them, at their checked offsets.
fn reference_module<'a>(
    session: &Session,
    module: &'a super::session::LoadedModule,
    source: &str,
) -> std::borrow::Cow<'a, Module<Surface>> {
    // A prompt import has offsets in the prompt, never in the file.
    let appended = session.current() == Some(module.path.as_str())
        && session.temporary(module.module.imports.len().saturating_sub(1))
        && !module.module.imports.is_empty();
    if appended
        || session.is_scratch(&module.path)
            && session
                .inputs
                .as_ref()
                .is_some_and(|inputs| !inputs.groups.is_empty())
    {
        std::borrow::Cow::Owned(
            crate::pass::parser::parse(source).expect("a loaded module has already parsed"),
        )
    } else {
        std::borrow::Cow::Borrowed(&module.module)
    }
}

fn cmd_source_refs(
    session: &Session,
    query: &str,
    selector: &ImportItem,
    found: &Resolved,
) -> String {
    use crate::tokens::{SourceNameKind, dump_with_module, source_references};
    let short = selector_name(selector);
    let kind = match found.selected_item() {
        Item::LiteralAlias(_, _) => SourceNameKind::Value,
        Item::Macro(_, _) => SourceNameKind::Macro,
        Item::Equiv(_, _) => SourceNameKind::Equiv,
        _ => unreachable!("source references select an erased declaration"),
    };
    let leaf = found.short_name.as_str();
    let mut hits = Vec::new();
    for (session, modules) in session.reference_scopes() {
        for module in modules {
            let Some(source) = session.source_of(&module.file_path) else {
                continue;
            };
            let mut offsets = Vec::new();
            let checked = reference_module(session, module, source);
            for reference in source_references(source, &checked).unwrap_or_default() {
                if reference.kind == kind
                    && crate::scope_walk::source_binding(&checked, &reference).is_some_and(
                        |binding| binding.module == found.module_path && binding.name == leaf,
                    )
                {
                    offsets.push(reference.span.start);
                }
            }
            for import in &checked.imports {
                if let ImportKind::Selective { from, items } = &import.kind
                    && module_path_key(from) == found.module_path
                {
                    for item in items
                        .iter()
                        .filter(|item| selector_name(item) == found.short_name)
                    {
                        if let ImportItem::Name {
                            alias: Some(alias), ..
                        } = item
                        {
                            offsets.push(alias.span.start);
                        }
                        let span = import_item_span(item);
                        if let Some(token) = dump_with_module(source, &checked)
                            .unwrap_or_default()
                            .into_iter()
                            .find(|token| {
                                span.start <= token.span.start
                                    && token.span.end <= span.end
                                    && source
                                        .get(token.span.start as usize..token.span.end as usize)
                                        == Some(leaf)
                            })
                        {
                            offsets.push(token.span.start);
                        }
                    }
                }
            }
            offsets.sort_unstable();
            offsets.dedup();
            for offset in offsets {
                hits.extend(RefHit::at(session, module, source, offset));
            }
        }
    }
    render_refs(hits, &short, query)
}

fn import_item_span(item: &ImportItem) -> crate::span::Span {
    match item {
        ImportItem::Name { span, .. } | ImportItem::OperatorPattern { span, .. } => *span,
    }
}

fn cmd_operator_refs(
    session: &Session,
    query: &str,
    found: Option<&Resolved>,
    grammar: &crate::ast::OperatorGrammar,
) -> String {
    let mut hits = Vec::new();
    if let Some(found) = found {
        let source_grammar = crate::pass::parser::parse_operator_grammar(&found.short_name)
            .expect("resolved operator has a complete source grammar");
        for (session, modules) in session.reference_scopes() {
            for m in modules {
                let Some(source) = session.source_of(&m.file_path) else {
                    continue;
                };
                let mut offsets = Vec::new();
                let mut local_grammars = Vec::new();
                if m.path == found.module_path {
                    offsets.push(found.item.span().start);
                    local_grammars.push(&source_grammar);
                }
                let checked = reference_module(session, m, source);
                for import in &checked.imports {
                    if let ImportKind::Selective { from, items } = &import.kind
                        && module_path_key(from) == found.module_path
                    {
                        for item in items {
                            if let ImportItem::OperatorPattern {
                                grammar: imported,
                                alias,
                                ..
                            } = item
                                && imported == &source_grammar
                            {
                                local_grammars
                                    .push(alias.as_ref().map_or(imported, |alias| &alias.local));
                                offsets.push(import_item_span(item).start);
                            }
                        }
                    }
                }
                for local in local_grammars {
                    offsets.extend(
                        super::operator_refs::uses(&checked, source, local)
                            .into_iter()
                            .map(|span| span.start),
                    );
                }
                offsets.sort_unstable();
                offsets.dedup();
                for offset in offsets {
                    hits.extend(RefHit::at(session, m, source, offset));
                }
            }
        }
    }
    render_refs(hits, &grammar.render(), query)
}

fn render_refs(mut hits: Vec<RefHit>, short: &str, name: &str) -> String {
    if hits.is_empty() {
        // A compound-expression argument suggests the value views.
        return hint_for(
            format!("no references to `{short}` in loaded modules"),
            "refs",
            name,
        );
    }
    hits.sort_by(|a, b| {
        a.module
            .cmp(&b.module)
            .then(a.line.cmp(&b.line))
            .then(a.col.cmp(&b.col))
    });
    let mut out = format!("references to `{short}`:");
    for h in hits {
        let _ = write!(out, "\n  {}:{}:{}  {}", h.module, h.line, h.col, h.context);
    }
    out
}

/// One `:refs` hit: where the name appears and the label of its
/// enclosing top-level item (or `in module <path>` when no item
/// contains it).
struct RefHit {
    module: String,
    line: usize,
    col: usize,
    context: String,
}

impl RefHit {
    fn at(
        session: &Session,
        entry: &super::session::LoadedModule,
        source: &str,
        offset: u32,
    ) -> Option<Self> {
        let label = session.module_label(&entry.path);
        let mut binding_group = None;
        let (line, col) = if session.is_scratch(&entry.path) {
            let inputs = session.inputs.as_ref()?;
            let input = inputs.original(offset)?;
            binding_group = inputs.groups.values().find_map(|(range, names)| {
                range
                    .contains(&(input as usize))
                    .then(|| format!("in let {names}"))
            });
            line_col(&inputs.text, input)
        } else {
            line_col(source, offset)
        };
        Some(Self {
            module: label.to_owned(),
            line,
            col,
            context: binding_group
                .or_else(|| {
                    entry.module.items.iter().find_map(|item| match item {
                        Item::FnDef(f)
                            if session.binding(&entry.path, &f.name).is_some()
                                && (item.span().start..item.span().end).contains(&offset) =>
                        {
                            Some(format!("in let {}", f.name))
                        }
                        _ => None,
                    })
                })
                .unwrap_or_else(|| enclosing_item_label(&entry.module, label, offset)),
        })
    }
}

/// Label for `:refs`: name the top-level item whose declaration span
/// contains `offset`, formatted as `in <kind> <name>` — e.g.
/// `in fn parse_op`, `in type Token`, `in op _ + _`, `in equiv id_eq`. A reference outside every item — an
/// `import` clause's name, the `mod ...;` header — gets
/// `in module <module-path>`. Each item's `meta.span` covers the
/// whole declaration (header + body), so the first item whose span
/// contains `offset` is the enclosing one.
fn enclosing_item_label(module: &Module<Surface>, module_path: &str, offset: u32) -> String {
    for item in &module.items {
        let span = item.span();
        if span.start <= offset && offset < span.end {
            if let Item::RecGroup(group, _) = item {
                return group
                    .members
                    .iter()
                    .find(|member| {
                        member.meta.span.start <= offset && offset < member.meta.span.end
                    })
                    .map(|member| format!("in fn {}", member.name))
                    .unwrap_or_else(|| format!("in module {module_path}"));
            }
            if let Item::TypeRecGroup(group) = item {
                return group
                    .members
                    .iter()
                    .find(|member| {
                        let span = member.meta().span;
                        span.start <= offset && offset < span.end
                    })
                    .map(|member| match member {
                        crate::ast::TypeRecMember::TypeAlias(alias) => {
                            format!("in type {}", alias.name)
                        }
                        crate::ast::TypeRecMember::Newtype(newtype) => {
                            format!("in type {}", newtype.name)
                        }
                        crate::ast::TypeRecMember::Labels(labels, _) => {
                            nominal_context_label(labels, module_path, offset)
                        }
                    })
                    .unwrap_or_else(|| format!("in module {module_path}"));
            }
            if let Item::Labels(labels, _) = item {
                return nominal_context_label(labels, module_path, offset);
            }
            return item_label(item, module_path);
        }
    }
    format!("in module {module_path}")
}

fn nominal_context_label(
    labels: &crate::ast::Labels<Surface>,
    module_path: &str,
    offset: u32,
) -> String {
    labels
        .entries
        .iter()
        .find(|entry| entry.meta.span.start <= offset && offset < entry.meta.span.end)
        .map(|entry| &entry.name)
        .or(labels.type_alias_name.as_ref())
        .map_or_else(
            || format!("in module {module_path}"),
            |name| format!("in type {name}"),
        )
}

/// Render one item's `:refs` label. Fixed and variadic operators use
/// their complete tagged grammar. Items without a declared name,
/// such as an anonymous nominal container, fall back to the module label.
fn item_label(item: &Item<Surface>, module_path: &str) -> String {
    match item {
        Item::FnDef(d) => format!("in fn {}", d.name),
        Item::RecGroup(_, _) => unreachable!("recursive members are selected by their own span"),
        Item::TypeRecGroup(_) => {
            unreachable!("recursive type members are selected by their own span")
        }
        Item::Newtype(n) => format!("in type {}", n.name),
        Item::TypeAlias(a) => format!("in type {}", a.name),
        Item::LiteralAlias(l, _) => format!("in literal {}", l.name),
        Item::Macro(s, _) => format!("in macro {}", s.name),
        Item::Equiv(e, _) => format!("in equiv {}", e.name),
        Item::Labels(t, _) => match &t.type_alias_name {
            Some(n) => format!("in type {n}"),
            // Entry-local references are selected by their spans above.
            None => format!("in module {module_path}"),
        },

        Item::HostType(h) => format!("in host type {}", h.name),
        Item::HostFn(h) => format!("in host fn {}", h.name),
        // Name the op by its canonical name — covers variadics too.
        Item::Op(o, _) => format!("in {}", crate::pass::parser::op_name(&o.body)),
        Item::VariadicOperator(f, _) => format!("in {}", crate::pass::parser::variadic_name(f)),
    }
}

// ── name resolution ─────────────────────────────────────────────────────────

/// A resolved name: the owning module, the item, and display names.
struct Resolved {
    /// The owning module's slash key (rendered to the
    /// surface `/` spelling at display sites).
    module_path: String,
    /// The item's short (un-qualified) name.
    short_name: String,
    /// The name as the user should see it echoed — the FQN when the
    /// resolution was qualified, the short name otherwise.
    display_name: String,
    /// The owning module's Surface AST (for `:doc` directive scope).
    module: Module<Surface>,
    /// The resolved top-level item.
    item: Item<Surface>,
    /// Absolute path to the owning module's `.kio` file. Used by
    /// `:source` to slice preceding comments out of the on-disk text.
    file_path: std::path::PathBuf,
}

impl Resolved {
    fn has_typed_identity(&self) -> bool {
        match self.selected_item() {
            Item::FnDef(_)
            | Item::HostFn(_)
            | Item::HostType(_)
            | Item::TypeAlias(_)
            | Item::Newtype(_)
            | Item::Labels(_, _) => true,
            // These source declarations have no binder in the typed position index.
            Item::LiteralAlias(_, _) | Item::Equiv(_, _) | Item::Macro(_, _) => false,
            Item::Op(_, _) | Item::VariadicOperator(_, _) => {
                unreachable!("operator references select their Surface grammar")
            }
            Item::RecGroup(_, _) | Item::TypeRecGroup(_) => {
                unreachable!("resolved declaration projects its selected group member")
            }
        }
    }

    fn name_span(&self, session: &Session) -> Option<crate::span::Span> {
        use crate::doc_entry::DocEntry;
        use crate::pass::typecheck_full::ResolvedBinder;
        let entry = self.doc_entry()?;
        let identity = match &entry {
            DocEntry::Fn(_) | DocEntry::RecFn(_) => Some(ResolvedBinder::Fn {
                module_path: self.module_path.clone(),
                name: self.short_name.clone(),
            }),
            DocEntry::HostFn(_) => Some(ResolvedBinder::HostEnvFn {
                module_path: self.module_path.clone(),
                name: self.short_name.clone(),
            }),
            DocEntry::HostType(_) => Some(ResolvedBinder::HostType {
                module_path: self.module_path.clone(),
                name: self.short_name.clone(),
            }),
            _ => None,
        };
        if let Some(identity) = identity {
            return session
                .analysis()?
                .position_index
                .declaration_site(&identity)
                .map(|(_, span)| span);
        }
        match entry {
            DocEntry::Macro(def) => Some(def.name_span),

            _ => entry.type_name_span(),
        }
    }

    fn doc_entry(&self) -> Option<crate::doc_entry::DocEntry<'_>> {
        crate::doc_entry::doc_entry_for_name(&self.item, &self.short_name)
    }

    fn selected_item(&self) -> Item<Surface> {
        match &self.item {
            Item::RecGroup(group, _) => Item::FnDef(
                group
                    .members
                    .iter()
                    .find(|member| member.name == self.short_name)
                    .cloned()
                    .expect("resolved recursion group contains selected member")
                    .into_impure(),
            ),
            Item::TypeRecGroup(group) => match group
                .members
                .iter()
                .find(|member| match member {
                    crate::ast::TypeRecMember::TypeAlias(alias) => alias.name == self.short_name,
                    crate::ast::TypeRecMember::Newtype(newtype) => newtype.name == self.short_name,
                    crate::ast::TypeRecMember::Labels(labels, _) => {
                        labels.type_alias_name.as_deref() == Some(self.short_name.as_str())
                            || labels
                                .entries
                                .iter()
                                .any(|entry| entry.name == self.short_name)
                    }
                })
                .cloned()
                .expect("resolved type-recursive group contains selected member")
            {
                crate::ast::TypeRecMember::TypeAlias(alias) => Item::TypeAlias(alias),
                crate::ast::TypeRecMember::Newtype(newtype) => Item::Newtype(newtype),
                crate::ast::TypeRecMember::Labels(labels, ext) => Item::Labels(labels, ext),
            },
            item => item.clone(),
        }
    }
}

pub(super) fn selector_name(selector: &ImportItem) -> String {
    match selector {
        ImportItem::Name { name, .. } => name.clone(),

        ImportItem::OperatorPattern { grammar, .. } => grammar.render(),
    }
}

pub(crate) fn qualified_selector(module: &str, name: &str) -> String {
    if name.starts_with("op ") || name.starts_with("op_var ") || name.starts_with("op_macro ") {
        format!("{module}.({name})")
    } else {
        format!("{module}.{name}")
    }
}

pub(super) fn selector_matches(item: &Item<Surface>, selector: &ImportItem) -> bool {
    match selector {
        ImportItem::Name { name, .. } => {
            !matches!(item, Item::Op(_, _) | Item::VariadicOperator(_, _))
                && surface_item_declares(item, name)
        }

        ImportItem::OperatorPattern { grammar, .. } => {
            matches!(item, Item::Op(_, _) | Item::VariadicOperator(_, _))
                && crate::doc_entry::doc_entry_for_name(item, &grammar.render()).is_some()
        }
    }
}

fn declaration_in(session: &Session, module: &str, selector: &ImportItem) -> Option<Resolved> {
    let entry = session.module(module)?;
    let item = entry
        .module
        .items
        .iter()
        .find(|item| selector_matches(item, selector))?;
    let name = selector_name(selector);
    Some(Resolved {
        module_path: module.to_owned(),
        display_name: qualified_selector(session.module_label(module), &name),
        short_name: name,
        module: entry.module.clone(),
        item: item.clone(),
        file_path: entry.file_path.clone(),
    })
}

pub(super) use crate::pass::parser::parse_declaration_query as declaration_query;

fn resolve_declaration(session: &Session, query: &str) -> Option<Resolved> {
    let (provider, selector) = declaration_query(query).ok()?;
    if let Some(provider) = provider {
        let path = resolve_module_arg(session, &module_path_key(&provider))?;
        return declaration_in(session, &path, &selector);
    }
    let current = session.current()?;
    if let Some(mut found) = declaration_in(session, current, &selector) {
        found.display_name = found.short_name.clone();
        return Some(found);
    }
    for import in &session.module(current)?.module.imports {
        if let ImportKind::Selective { items, from } = &import.kind
            && let Some(source) = items.iter().find(|item| match (item, &selector) {
                (ImportItem::Name { .. }, ImportItem::Name { name, .. }) => {
                    item.as_local_name() == Some(name.as_str())
                }
                (
                    ImportItem::OperatorPattern { grammar, alias, .. },
                    ImportItem::OperatorPattern {
                        grammar: selected, ..
                    },
                ) => alias.as_ref().map_or(grammar, |alias| &alias.local) == selected,
                _ => false,
            })
        {
            return declaration_in(session, &module_path_key(from), source);
        }
    }
    None
}

/// A resolved compiler-provided builtin, optionally with the loaded
/// module that brought it into scope.
struct ResolvedBuiltin {
    doc: crate::builtin_docs::BuiltinDoc,
    via_module: Option<String>,
}

/// Resolve `name` to a top-level item.
///
/// - A fully-qualified `X/a/b.name` is split into a module path and a
///   final item segment; the module must be loaded and must declare
///   the item.
/// - A bare `name` resolves through the current scope: an
///   item the current module declares, or a name it selectively
///   imports (resolved to the source module). With no current
///   module, a bare name does not resolve.
fn resolve_name(session: &Session, name: &str) -> Option<Resolved> {
    if let Some((module_path, short)) = split_fqn(session, name) {
        let entry = session.module(&module_path)?;
        let item = entry
            .module
            .items
            .iter()
            .find(|it| surface_item_declares(it, short.as_str()))?;
        return Some(Resolved {
            display_name: format!("{}.{short}", session.module_label(&module_path)),
            module_path: module_path.clone(),
            short_name: short.clone(),
            module: entry.module.clone(),
            item: item.clone(),
            file_path: entry.file_path.clone(),
        });
    }

    // Bare name: resolve through the current scope.
    let current = session.current()?;
    let cur_entry = session.module(current)?;

    // (1) An item the current module declares.
    if let Some(item) = cur_entry
        .module
        .items
        .iter()
        .find(|it| surface_item_declares(it, name))
    {
        return Some(Resolved {
            module_path: current.to_owned(),
            short_name: name.to_owned(),
            display_name: name.to_owned(),
            module: cur_entry.module.clone(),
            item: item.clone(),
            file_path: cur_entry.file_path.clone(),
        });
    }

    // (2) A name the current module selectively imports — resolve to
    // the source module if it is loaded.
    for u in &cur_entry.module.imports {
        if let ImportKind::Selective { items, from } = &u.kind {
            let imported = items.iter().find(|item| item.as_local_name() == Some(name));
            if let Some(imported) = imported {
                let source = imported.as_name().unwrap_or(name);
                let from_path = module_path_key(from);
                if let Some(src_entry) = session.module(&from_path)
                    && let Some(item) = src_entry
                        .module
                        .items
                        .iter()
                        .find(|it| surface_item_declares(it, source))
                {
                    return Some(Resolved {
                        display_name: format!("{}.{source}", surface_module_path(&from_path)),
                        module_path: from_path.clone(),
                        short_name: source.to_owned(),
                        module: src_entry.module.clone(),
                        item: item.clone(),
                        file_path: src_entry.file_path.clone(),
                    });
                }
            }
        }
    }

    None
}

/// Resolve `name` as a compiler-provided builtin in scope.
fn resolve_builtin(session: &Session, name: &str) -> Option<ResolvedBuiltin> {
    let doc = crate::builtin_docs::doc_for_label(name)?;
    if matches!(
        doc.signature,
        crate::builtin_docs::BuiltinSignature::ModuleImport
    ) {
        return Some(ResolvedBuiltin {
            doc,
            via_module: None,
        });
    }
    let via_module = builtin_scope_module(session, doc.module)?;
    Some(ResolvedBuiltin {
        doc,
        via_module: Some(via_module),
    })
}

fn builtin_scope_module(
    session: &Session,
    builtin_module: crate::builtin_docs::BuiltinModule,
) -> Option<String> {
    if let Some(cur) = session.current()
        && let Some(entry) = session.module(cur)
        && module_imports_builtin(&entry.module, builtin_module)
    {
        return Some(cur.to_owned());
    }
    for m in session.modules_in_load_order() {
        if module_imports_builtin(&m.module, builtin_module) {
            return Some(m.path.clone());
        }
    }
    None
}

fn module_imports_builtin(
    module: &Module<Surface>,
    builtin_module: crate::builtin_docs::BuiltinModule,
) -> bool {
    module.imports.iter().any(|u| match builtin_module {
        crate::builtin_docs::BuiltinModule::Intrinsics => matches!(u.kind, ImportKind::Intrinsics),
        crate::builtin_docs::BuiltinModule::Comptime => matches!(u.kind, ImportKind::Comptime),
    })
}

fn builtin_kind_label(module: crate::builtin_docs::BuiltinModule) -> &'static str {
    match module {
        crate::builtin_docs::BuiltinModule::Intrinsics => "intrinsic",
        crate::builtin_docs::BuiltinModule::Comptime => "compile-time helper",
    }
}

fn which_for_builtin(builtin: &ResolvedBuiltin) -> String {
    match &builtin.via_module {
        Some(via_module) => format!(
            "`{}` is a {} in scope via `{}` in {}",
            builtin.doc.name,
            builtin_kind_label(builtin.doc.module),
            builtin.doc.module.import_line(),
            surface_module_path(via_module)
        ),
        None => format!(
            "`{}` is a compiler-provided builtin import",
            builtin.doc.name
        ),
    }
}

/// Resolve a complete tagged grammar in the current module's explicit scope.
fn resolve_operator(session: &Session, spelling: &str) -> Option<Resolved> {
    let grammar = crate::pass::parser::parse_operator_grammar(spelling).ok()?;
    let target = grammar.render();
    let current = session.current()?;
    let current_entry = session.module(current)?;
    let find = |entry: &crate::repl_core::session::LoadedModule, target: &str| {
        entry
            .module
            .items
            .iter()
            .find(|item| {
                matches!(item, Item::Op(_, _) | Item::VariadicOperator(_, _))
                    && crate::doc_entry::doc_entry_for_name(item, target).is_some()
            })
            .cloned()
    };
    if let Some(item) = find(current_entry, &target) {
        return Some(resolved_operator(
            current,
            &current_entry.module,
            &item,
            current_entry,
            &target,
        ));
    }
    for import in &current_entry.module.imports {
        let ImportKind::Selective { items, from } = &import.kind else {
            continue;
        };
        let Some(source_grammar) = items.iter().find_map(|item| match item {
            crate::ast::ImportItem::OperatorPattern {
                grammar: selected,
                alias,
                ..
            } if alias.as_ref().map_or(selected, |alias| &alias.local) == &grammar => {
                Some(selected)
            }
            _ => None,
        }) else {
            continue;
        };
        let source = source_grammar.render();
        let provider_path = module_path_key(from);
        let provider = session.module(&provider_path)?;
        if let Some(item) = find(provider, &source) {
            return Some(resolved_operator(
                &provider_path,
                &provider.module,
                &item,
                provider,
                &source,
            ));
        }
    }
    None
}

fn resolved_operator(
    module_path: &str,
    module: &Module<Surface>,
    item: &Item<Surface>,
    entry: &crate::repl_core::session::LoadedModule,
    display: &str,
) -> Resolved {
    Resolved {
        module_path: module_path.to_owned(),
        short_name: display.to_owned(),
        display_name: display.to_owned(),
        module: module.clone(),
        item: item.clone(),
        file_path: entry.file_path.clone(),
    }
}

/// Split a name into `(module_path, short)` when it is a
/// fully-qualified path naming a loaded module. Returns `None` for a
/// bare name or a dotted member path whose prefix is not a loaded module.
fn split_fqn(session: &Session, name: &str) -> Option<(String, String)> {
    let idx = name.rfind('.')?;
    // Only exact module paths are declaration selectors here. A local
    // alias in :t or :pure must still go through expression checking.
    let module_path = loaded_path(session, &name[..idx])?;
    let short = &name[idx + 1..];
    (!short.is_empty()).then(|| (module_path, short.to_owned()))
}

fn loaded_path(session: &Session, arg: &str) -> Option<String> {
    if arg == "__scratch__" {
        return session.scratch_key().map(str::to_owned);
    }
    let key = module_arg_to_key(arg);
    if session.is_scratch(&key) {
        return None;
    }
    session.module(&key).map(|_| key)
}

/// Declaration commands also accept a module alias in the current scope.
fn resolve_module_arg(session: &Session, arg: &str) -> Option<String> {
    if let Some(key) = loaded_path(session, arg) {
        return Some(key);
    }
    // A module alias bound by the current module.
    let current = session.current()?;
    let cur_entry = session.module(current)?;
    for u in &cur_entry.module.imports {
        if let ImportKind::Qualified { path, alias, .. } = &u.kind
            && alias == arg
        {
            let target = module_path_key(path);
            if session.module(&target).is_some() {
                return Some(target);
            }
        }
    }
    None
}

// ── shared helpers ───────────────────────────────────────────────────────────

/// The System-F type of a `fn` declaration.
fn fn_def_type<PurityField>(f: &FnDef<Surface, PurityField>) -> crate::ast::Type<Surface> {
    f.sig.signature_ty(f.ret.clone(), f.meta.span)
}

/// The declared (short) name of a Surface item, or `None` for an
/// anonymous one.
fn surface_item_name(item: &Item<Surface>) -> Option<&str> {
    match item {
        Item::FnDef(d) => Some(&d.name),
        Item::RecGroup(g, _) => rec_group_module_members(g).next().map(|f| f.name.as_str()),
        Item::TypeRecGroup(g) => g.members.first().and_then(|member| match member {
            crate::ast::TypeRecMember::TypeAlias(alias) => Some(alias.name.as_str()),
            crate::ast::TypeRecMember::Newtype(newtype) => Some(newtype.name.as_str()),
            crate::ast::TypeRecMember::Labels(labels, _) => labels.type_alias_name.as_deref(),
        }),
        Item::TypeAlias(a) => Some(&a.name),
        Item::LiteralAlias(l, _) => Some(&l.name),
        Item::Macro(s, _) => Some(&s.name),
        Item::Newtype(n) => Some(&n.name),
        Item::Labels(t, _) => t.type_alias_name.as_deref(),

        Item::Equiv(e, _) => Some(&e.name),
        Item::HostType(h) => Some(&h.name),
        Item::HostFn(h) => Some(&h.name),
        Item::Op(o, _) => match &o.body {
            crate::ast::OpBody::Normal { function, .. } => {
                function.last().map(crate::ast::PathSegment::as_str)
            }
        },
        Item::VariadicOperator(_, _) => None,
    }
}

fn surface_item_declares(item: &Item<Surface>, name: &str) -> bool {
    match item {
        Item::RecGroup(g, _) => rec_group_module_members(g).any(|f| f.name == name),
        Item::TypeRecGroup(_) => crate::doc_entry::doc_entry_for_name(item, name).is_some(),
        Item::Labels(_, _) => crate::doc_entry::doc_entry_for_name(item, name).is_some(),
        _ => surface_item_name(item) == Some(name),
    }
}

fn rec_group_module_members(
    g: &crate::ast::RecGroup<Surface>,
) -> impl Iterator<Item = &FnDef<Surface, ()>> {
    g.members.iter()
}

pub(super) fn module_path_key(path: &crate::ast::ModulePath) -> String {
    path.segments
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn surface_module_path(key: &str) -> String {
    key.to_owned()
}

fn module_arg_to_key(arg: &str) -> String {
    arg.to_owned()
}

/// 1-based `(line, column)` of a byte offset within `source`.
fn line_col(source: &str, offset: u32) -> (usize, usize) {
    let off = (offset as usize).min(source.len());
    let mut line = 1;
    let mut col = 1;
    for ch in source[..off].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Format the "name did not resolve" diagnostic, hinting whether the
/// failure is a no-current-module situation.
fn unresolved(session: &Session, name: &str) -> String {
    if session.current().is_none() {
        format!(
            "`{name}` did not resolve — no current module is set, so only fully-qualified names (`X/a/b.name`) resolve. `:enter <module-path>` loads a module."
        )
    } else {
        format!(
            "`{name}` did not resolve in the current scope — `:scope` lists \
             everything in scope"
        )
    }
}

/// Render the primary load failure with its exact captured related sources.
pub(crate) fn render_failure(
    failure: &crate::cmd::check::AnalysisFailure,
    color: crate::diagnostic::ColorMode,
) -> String {
    let located = failure.primary_error();
    crate::diagnostic::render_with_sources(
        &located.file_path,
        failure
            .sources
            .get(&located.file_path)
            .map_or("", String::as_str),
        &failure.sources,
        None,
        &located.error,
        color,
    )
}

/// Every spelling for a canonical command — the canonical name plus each
/// synonym folding onto it (`:help` carries two, `:h` and `:?`) — ordered
/// full-name-first for the `:help` block. An abbreviation is by
/// definition shorter than the command it abbreviates, so the longest
/// spelling leads and the shorter forms follow, regardless of which
/// spelling [`SYNONYMS`] happens to make canonical. A stable sort keeps
/// declaration order among ties (`:h` before `:?`). Deriving the row from
/// the synonym table means a command gaining an alias shows it here
/// automatically.
fn display_spellings(canonical: &'static str) -> Vec<&'static str> {
    let mut spellings: Vec<&'static str> = vec![canonical];
    spellings.extend(
        SYNONYMS
            .iter()
            .filter(|(_, long)| *long == canonical)
            .map(|(short, _)| *short),
    );
    spellings.sort_by_key(|s| std::cmp::Reverse(s.len()));
    spellings
}

/// The `:help` text — commands grouped, synonyms shown inline. The
/// command rows are rendered from [`HELP_SECTIONS`], the single source
/// of truth shared with the popup-menu description column, so the help
/// block and the menu descriptions can never drift.
fn help_text() -> String {
    /// The width the primary-spelling column is padded to (`:references`,
    /// the widest full name at 11 chars including the `:`), so the
    /// abbreviation column lines up across rows.
    const PRIMARY_COL: usize = 12;
    /// The width the abbreviation-or-blank column is padded to (`:h :?`,
    /// help's two short forms, is the widest at 5 chars), so the argument
    /// / summary column lines up.
    const ALIAS_COL: usize = 6;
    /// The width the argument-hint column is padded to
    /// (`<name-or-expression>` is the widest hint), so every summary starts at
    /// the same column.
    const ARG_COL: usize = 21;

    let mut out = String::from("kio repl — interactive Kio\n");
    for (section, rows) in HELP_SECTIONS {
        out.push('\n');
        out.push_str(section);
        out.push_str(":\n");
        for row in *rows {
            let spellings = display_spellings(row.canonical);
            let primary = format!(":{}", spellings[0]);
            let aliases = spellings[1..]
                .iter()
                .map(|s| format!(":{s}"))
                .collect::<Vec<_>>()
                .join(" ");
            // Primary spelling padded, abbreviation(s) (or blank) padded,
            // arg-hint padded, then the summary — one aligned layout.
            let _ = writeln!(
                out,
                "  {primary:PRIMARY_COL$} {aliases:ALIAS_COL$}{arg:ARG_COL$} {summary}",
                arg = row.arg,
                summary = row.summary,
            );
        }
    }
    out.push_str(
        "\n\
In scratch, try let sample = () and then :normalize sample.
The final semicolon on a prompt let is optional. Press Ctrl-J to insert
a newline, or Shift-Enter when your terminal supports it.
Enter an import, function or type as you would in a module. Revise a
definition by entering it again. Use :undef name to remove it.

:enter billing lets you try expressions with billing’s private names.
You can add definitions here too. Use import __scratch__ as s; to
refer to s.sample. :leave returns to scratch. Each module keeps its
prompt imports and definitions until you use :reset or quit.
On submission, the REPL reloads saved changes that pass checking.
Definitions in files take priority.

Type a name like foo, demo/a/b.item or an operator to see its signature
and documentation. Use :normalize foo to reduce it instead.
Use :scope to see which names are available.

As you type an expression, you can see its type or an error.
Press Enter to show its type and normal form. Try ((), ()) or the
name of a value you defined with let at the prompt.

Declaration selectors (:signature, :source, :doc, :which, :refs):
  :sig name                 :sig demo/a/b.name
  :sig op _ + _             :sig demo/a/b.(op _ + _)
  :sig Field                :sig demo/a/b.(op_var [* *])
Qualified operators require the outer parentheses; inner pattern
parentheses such as (=) keep their import meaning. Module aliases work too.
These selectors are not expression syntax.",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── parsing ──────────────────────────────────────────────────────────────

    #[test]
    fn parse_non_colon_line_is_a_bare_input_query() {
        // A non-`:` line is a bare-input query, not an error —
        // the dispatcher classifies it at run time.
        assert_eq!(
            parse_command("hello"),
            Ok(Command::Expr("hello".to_owned()))
        );
        assert_eq!(
            parse_command("1 + 2"),
            Ok(Command::Expr("1 + 2".to_owned()))
        );
    }

    #[test]
    fn parse_normalize_command() {
        assert_eq!(
            parse_command(":normalize 1 + 2"),
            Ok(Command::Normalize("1 + 2".to_owned()))
        );
        // The `:norm` short form folds onto `:normalize`.
        assert_eq!(
            parse_command(":norm 1 + 2"),
            Ok(Command::Normalize("1 + 2".to_owned()))
        );
        // `:normalize` needs an argument.
        assert!(parse_command(":normalize").is_err());
    }

    #[test]
    fn parse_pure_command() {
        assert_eq!(
            parse_command(":pure identity(())"),
            Ok(Command::Pure("identity(())".to_owned()))
        );
        let error = parse_command(":pure").expect_err("`:pure` needs an argument");
        assert!(error.0.contains("Usage: :pure"), "got: {}", error.0);
    }

    #[test]
    fn parse_signature_command() {
        assert_eq!(
            parse_command(":signature foo"),
            Ok(Command::Signature("foo".to_owned()))
        );
        // The `:sig` short form folds onto `:signature`.
        assert_eq!(
            parse_command(":sig foo"),
            Ok(Command::Signature("foo".to_owned()))
        );
        // `:signature` needs an argument.
        assert!(parse_command(":signature").is_err());
    }

    #[test]
    fn parse_source_short_synonym() {
        // `:src` folds onto `:source`.
        assert_eq!(
            parse_command(":src foo"),
            Ok(Command::Source("foo".to_owned()))
        );
        assert_eq!(
            parse_command(":source foo"),
            Ok(Command::Source("foo".to_owned()))
        );
    }

    #[test]
    fn parse_enter_with_path() {
        assert_eq!(
            parse_command(":enter pkg/a"),
            Ok(Command::Enter("pkg/a".to_owned()))
        );
    }

    #[test]
    fn entering_and_leaving_are_explicit() {
        for input in [
            ":l pkg/a",
            ":load pkg/a",
            ":u pkg/a",
            ":unload pkg/a",
            ":leave pkg/a",
        ] {
            assert!(parse_command(input).is_err(), "{input}");
        }
        assert_eq!(parse_command(":leave"), Ok(Command::Leave));
        for input in [":undef", ":undef -r", ":undef a b"] {
            assert!(parse_command(input).is_err(), "{input}");
        }
    }

    #[test]
    fn packages_command_reads_complete_overlay_package_files() {
        let root = PathBuf::from("/kio-wasm/demo");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("demo.pkg.kio"),
            "pkg demo;\n\nbridge { main; }\n".to_owned(),
        );
        files.insert(root.join("src/main.kio"), "mod main;\n".to_owned());
        files.insert(root.join("sub/inner.pkg.kio"), "pkg inner;\n".to_owned());
        let mut session = Session::new_in_memory(root, files);

        let list = Command::Packages(None).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(list.output.contains("demo"), "got:\n{}", list.output);

        assert!(list.output.contains("inner"), "{}", list.output);
        let inner = Command::Packages(Some("inner".to_owned())).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(inner.output.contains("pkg inner"), "{}", inner.output);
        let contract = Command::Packages(Some("demo".to_owned())).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            contract.output.contains("pkg demo"),
            "got:\n{}",
            contract.output
        );
        assert!(
            contract.output.contains("main"),
            "got:\n{}",
            contract.output
        );
    }

    fn imported_operator_session() -> Session {
        let root = PathBuf::from("/kio-repl-tests/app");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n".to_owned(),
        );
        files.insert(
            root.join("src/app/syntax.kio"),
            "mod app/syntax;\npub fn choose(left: ., right: .) -> . { left }\npub op ? _ : _ { impl choose }\n"
                .to_owned(),
        );
        files.insert(
            root.join("src/app/main.kio"),
            "mod app/main;\nimport app/syntax {op ? _ : _}\nfn invoke() -> . { ? () : () }\n/// Runs [`@source invoke`].\npub fn run() -> . { invoke() }\n"
                .to_owned(),
        );
        Session::new_in_memory(root, files)
    }

    fn declaration_selector_session() -> Session {
        let root = PathBuf::from("/kio-repl-tests/selectors");
        let files = [
            ("demo/main.kio", include_str!("../../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/main.kio")),
            ("demo/ops.kio", include_str!("../../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/ops.kio")),
            ("demo/other.kio", include_str!("../../../test-data/goldens/00_success/repl_declaration_selectors/workdir/demo/other.kio")),
        ].into_iter().map(|(path, source)| (root.join(path), source.to_owned())).collect();
        let mut session = Session::new_in_memory(root, files);
        let result = Command::Enter("demo/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            result.output.starts_with("entered demo/main"),
            "{}",
            result.output
        );
        session
    }

    #[test]
    fn declaration_selector_parser_accepts_one_import_item() {
        use crate::pass::parser::parse_declaration_query;
        for query in [
            "default",
            "demo/ops.default",
            "op",
            "varop",
            "demo/ops.op",
            "demo/ops.varop",
            "Field",
            "demo/ops.Field",
            "op _ + _",
            "op _ ? __ : ___",
            "demo/ops.(op _ (=) _)",
            "demo/ops.(op _ ? __ : ___)",
            "demo/ops.(op_var [])",
            "demo/ops.(op_var [**])",
            "demo/ops.(op_var [* *])",
        ] {
            assert!(parse_declaration_query(query).is_ok(), "{query}");
        }
        for query in [
            "default Int",
            "demo/ops.default Int",
            "demo/ops.(default Int)",
            "op (_) ? __",
            "demo/ops.(op (_) ? __)",
            "demo/ops.(op _ .. _)",
            "demo/ops.op _ + _",
            "demo/ops.op_var [* *]",
            "demo/ops.(op)",
            "demo/ops.(choose)",
            "{field}",
            "demo/ops.{field}",
            "demo/ops.({field})",
            "demo/ops.(op _ + _, choose)",
            "demo/ops.(op _ + _",
            "choose as other",
            "import demo/ops {macro choose}",
            "choose, empty",
            "(op _ + _)",
        ] {
            assert!(parse_declaration_query(query).is_err(), "{query}");
        }
    }

    #[test]
    fn declaration_queries_keep_keyword_shaped_names() {
        let root = PathBuf::from("/kio-repl-tests/contextual-names");
        let source = "mod app; pub fn fn() -> . { () } pub fn type() -> . { () } pub fn lit() -> . { () } pub fn macro() -> . { () } pub fn op() -> . { () } pub fn op_macro() -> . { () } pub fn op_var() -> . { () }";
        let mut session = Session::new_in_memory(
            root.clone(),
            [(root.join("app.kio"), source.to_owned())]
                .into_iter()
                .collect(),
        );
        let loaded = Command::Enter("app".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.starts_with("entered app"),
            "{}",
            loaded.output
        );
        for name in ["fn", "type", "lit", "macro", "op", "op_macro", "op_var"] {
            for query in [name.to_owned(), format!("app.{name}")] {
                assert!(
                    cmd_signature(&session, &query, Palette::plain())
                        .contains(&format!("fn {name}()")),
                    "{query}"
                );
            }
        }
    }

    #[test]
    fn declaration_selectors_resolve_namespace_provider_and_references() {
        let s = declaration_selector_session();
        for (query, signature) in [
            ("op _ + _", "pub op _ + _ { impl choose }"),
            ("demo/ops.(op _ + _)", "pub op _ + _ { impl choose }"),
            ("arithmetic.(op _ (=) _)", "pub op _ (=) _ { impl choose }"),
            (
                "arithmetic.(op_var [* *])",
                "pub op_var [* *] { foldr choose empty }",
            ),
            (
                "arithmetic.(op_var [**])",
                "pub op_var [* *] { foldr choose empty }",
            ),
            ("arithmetic.Field", "pub type Field = Original;"),
            ("arithmetic.field", "pub fn field()"),
            ("arithmetic.op", "pub fn op()"),
            ("arithmetic.varop", "pub fn varop()"),
        ] {
            assert_eq!(
                cmd_signature(&s, query, Palette::plain()),
                signature,
                "{query}"
            );
        }
        assert_eq!(
            cmd_which(&s, "arithmetic.(op _ + _)"),
            "demo/ops.(op _ + _)"
        );
        assert_eq!(
            cmd_which(&s, "choose"),
            "`choose` is declared by several modules:\n  demo/ops.choose\n  demo/other.choose"
        );
        let refs = cmd_refs(&s, "arithmetic.(op _ + _)");
        assert!(
            refs.contains("in fn use")
                && refs.contains("in fn local")
                && refs.contains("in module demo/main"),
            "{refs}"
        );
        assert!(
            !refs.contains("demo/other") && !refs.contains("in fn choose"),
            "{refs}"
        );
        let refs = cmd_refs(&s, "arithmetic.Field");
        assert!(
            refs.contains("in fn alias_use") && refs.contains("in type Field"),
            "{refs}"
        );
        assert!(
            !refs.contains("in fn field") && !refs.contains("in fn function_use"),
            "{refs}"
        );
        let refs = cmd_refs(&s, "arithmetic.field");
        assert!(
            refs.contains("in fn function_use") && !refs.contains("in fn alias_use"),
            "{refs}"
        );
        for name in ["fn", "pub"] {
            let refs = cmd_refs(&s, &format!("demo/ops.{name}"));
            assert_eq!(refs.lines().count(), 3, "{refs}");
            assert!(
                refs.contains("in fn keyword_use") && refs.contains(&format!("in fn {name}")),
                "{refs}"
            );
            assert!(!refs.contains("demo/other"), "{refs}");
        }
    }

    #[test]
    fn command_completion_shows_the_declaration_the_short_name_selects() {
        use crate::repl_core::completion::{AstScopeProvider, NameSet, complete};
        let session = session_with(&[
            (
                "dep",
                "mod dep; pub fn read(first: ., second: .) { first } pub fn other_fn() { () } fn hidden() { () }",
            ),
            (
                "main",
                "mod main; import dep as other; fn read(page: .) { page }",
            ),
        ]);
        let names = NameSet::from_session(&session);
        let scope = AstScopeProvider::new(&names);
        for command in ["doc", "signature", "source", "refs", "type", "pure"] {
            let input = format!(":{command} ");
            let result = complete(&names, &scope, &input, input.len());
            let options = &result.candidates;
            let mut short = options.iter().filter(|c| c.label == "read");
            let read = short.next().unwrap();
            assert!(short.next().is_none(), "{command}: {options:?}");
            assert!(
                read.description.as_deref().unwrap().contains("page"),
                "{read:?}"
            );
            assert!(!options.iter().any(|c| c.label == "other_fn"), "{command}");
            assert_eq!(
                options.iter().any(|c| c.label == "other.hidden"),
                !matches!(command, "type" | "pure"),
                "{command}: {options:?}"
            );
            for label in ["dep.read", "other.read", "main.read", "other.other_fn"] {
                assert!(
                    options.iter().any(|c| c.label == label),
                    "{command}: {label}"
                );
            }
        }
        let input = ":which rea";
        let result = complete(&names, &scope, input, input.len());
        let mut short = result.candidates.iter().filter(|c| c.label == "read");
        let card = short.next().unwrap();
        assert!(short.next().is_none(), "{result:?}");
        assert!(
            !card
                .description
                .as_deref()
                .is_some_and(|s| s.contains("fn read"))
        );
        assert!(cmd_which(&session, "read").contains("several modules"));
    }

    #[test]
    fn command_completion_follows_selective_aliases_and_provider_search() {
        use crate::repl_core::completion::{AstScopeProvider, NameSet, complete};
        let session = session_with(&[
            (
                "demo/ops",
                include_str!(
                    "../../../test-data/goldens/00_success/repl_selective_import_aliases/workdir/demo/ops.kio"
                ),
            ),
            (
                "demo/main",
                include_str!(
                    "../../../test-data/goldens/00_success/repl_selective_import_aliases/workdir/demo/main.kio"
                ),
            ),
        ]);
        let names = NameSet::from_session(&session);
        let scope = AstScopeProvider::new(&names);
        let local = complete(&names, &scope, ":signature ", 11);
        let global = complete(&names, &scope, ":which ", 7);
        for (alias, original) in [
            ("first", "choose"),
            ("second", "choose"),
            ("op _ ++ _", "op _ + _"),
            ("op_var [% %]", "op_var [* *]"),
        ] {
            let candidate = local.candidates.iter().find(|c| c.label == alias).unwrap();
            assert!(
                !local.candidates.iter().any(|c| c.label == original),
                "{original}"
            );
            assert!(
                global.candidates.iter().any(|c| c.label == original),
                "{original}"
            );
            assert!(
                !global.candidates.iter().any(|c| c.label == alias),
                "{alias}"
            );
            let qualified = qualified_selector("demo/ops", original);
            assert!(
                local.candidates.iter().any(|c| c.label == qualified),
                "{qualified}"
            );
            let found = resolve_declaration(&session, &candidate.label).unwrap();
            assert_eq!(found.module_path, "demo/ops");
            assert_eq!(found.short_name, original);
        }
    }

    #[test]
    fn command_completion_keeps_recursive_undef_and_only_offers_prompt_names() {
        use crate::repl_core::completion::{AstScopeProvider, NameSet, complete};
        let (_root, mut saved) = session_with_analysis("main", "mod main; fn edit() { () }");
        let mut prompt = crate::repl_core::Prompt::default();
        let entered = parse_command("fn eddy() { () }").unwrap().run(
            &mut saved,
            &mut prompt,
            Palette::plain(),
        );
        assert_eq!(entered.output, "");
        let names = NameSet::from_session(prompt.scope(&saved));
        for prefix in [":undef ", ":undef -r "] {
            let mut input = format!("{prefix}ed");
            let result = complete(&names, &AstScopeProvider::new(&names), &input, input.len());
            let labels: Vec<_> = result.candidates.iter().map(|c| c.label.as_str()).collect();
            assert_eq!(labels, ["eddy"], "{input}");
            input.replace_range(result.replace, labels[0]);
            assert_eq!(input, format!("{prefix}eddy"));
        }
        let flag = complete(&names, &AstScopeProvider::new(&names), ":undef -", 8);
        assert_eq!(flag.candidates[0].label, "-r");
        let removed =
            parse_command(":undef -r eddy")
                .unwrap()
                .run(&mut saved, &mut prompt, Palette::plain());
        assert_eq!(removed.output, "removed eddy");
        let names = NameSet::from_session(prompt.scope(&saved));
        let after = complete(&names, &AstScopeProvider::new(&names), ":undef ed", 9);
        assert!(after.candidates.is_empty(), "{after:?}");
    }

    #[test]
    fn declaration_selector_completion_replaces_the_whole_argument() {
        use super::super::completion::{AstScopeProvider, NameSet, complete};
        let s = declaration_selector_session();
        let names = NameSet::from_session(&s);
        for command in ["sig", "src", "doc", "which", "refs"] {
            for (prefix, expected) in [
                ("arithmetic.(op _", "arithmetic.(op _ + _)"),
                ("demo/ops.(var", "demo/ops.(op_var [* *])"),
                ("op _", "op _ + _"),
                ("arithmetic.F", "arithmetic.Field"),
            ] {
                let line = format!(":{command} {prefix}");
                let result = complete(&names, &AstScopeProvider::new(&names), &line, line.len());
                assert_eq!(result.replace, command.len() + 2..line.len());
                assert!(
                    result.candidates.iter().any(|item| item.label == expected),
                    "{line}: {result:?}"
                );
            }
        }
        let line = ":sig arithmetic.(op _ + _)";
        let result = complete(&names, &AstScopeProvider::new(&names), line, line.len() - 3);
        assert_eq!(result.replace, 5..line.len());
        let label = &result
            .candidates
            .iter()
            .find(|item| item.label == "arithmetic.(op _ + _)")
            .unwrap()
            .label;
        assert_eq!(
            format!(
                "{}{}{}",
                &line[..result.replace.start],
                label,
                &line[result.replace.end..]
            ),
            line
        );
        for command in ["sig", "src", "doc", "refs", "which"] {
            let line = format!("  :{command} arithmetic.(op _ +");
            let result = complete(&names, &AstScopeProvider::new(&names), &line, line.len());
            assert_eq!(result.replace, command.len() + 4..line.len());
            let selected = result
                .candidates
                .iter()
                .find(|item| item.label == "arithmetic.(op _ + _)")
                .unwrap();
            let inserted = format!("{}{}", &line[..result.replace.start], selected.label);
            let mut session = declaration_selector_session();
            let output = parse_command(&inserted)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::plain(),
                )
                .output;
            assert!(
                !output.contains("did not resolve") && !output.contains("no references"),
                "{inserted}: {output}"
            );
        }
        for command in ["sig", "src", "doc", "refs", "which"] {
            for prefix in ["{", "arithmetic.{ori"] {
                let line = format!(":{command} {prefix}");
                let result = complete(&names, &AstScopeProvider::new(&names), &line, line.len());
                assert!(
                    result
                        .candidates
                        .iter()
                        .all(|item| !item.label.contains('{')),
                    "{result:?}"
                );
            }
            let line = format!(":{command} arithmetic.Ori");
            let result = complete(&names, &AstScopeProvider::new(&names), &line, line.len());
            let selected = result
                .candidates
                .iter()
                .find(|item| item.label == "arithmetic.Original")
                .unwrap();
            let inserted = format!("{}{}", &line[..result.replace.start], selected.label);
            let mut session = declaration_selector_session();
            let output = parse_command(&inserted)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::plain(),
                )
                .output;
            assert!(
                !output.contains("did not resolve") && !output.contains("no references"),
                "{inserted}: {output}"
            );
        }
    }

    fn slash_operator_session() -> Session {
        let root = PathBuf::from("/kio-repl-tests/slash");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n".to_owned(),
        );
        files.insert(
            root.join("src/app/syntax.kio"),
            "mod app/syntax;
pub fn choose[A](left: A, right: A) -> A { right }
pub op _ / _ { impl choose; };
"
            .to_owned(),
        );
        files.insert(
            root.join("src/app/value.kio"),
            "mod app/value;\npub fn item() -> . { () }\n".to_owned(),
        );
        files.insert(
            root.join("src/left/value.kio"),
            "mod left/value;\npub fn item(left: ., right: .) -> . { left }\n".to_owned(),
        );
        files.insert(
            root.join("src/app/main.kio"),
            "mod app/main;
import app/syntax {op _ / _}
import app/value as value;
import left/value as declared;
fn left() -> . { () }
fn other() -> . { () }
"
            .to_owned(),
        );
        Session::new_in_memory(root, files)
    }

    fn structural_totality_session() -> Session {
        let root = PathBuf::from("/kio-repl-tests/totality");
        let mut files = std::collections::BTreeMap::new();
        files.insert(
            root.join("totality.pkg.kio"),
            "pkg totality;\n\nbridge {\n  app/**;\n  macros;\n}\n".to_owned(),
        );
        files.insert(
            root.join("src/macros.kio"),
            r#"mod macros;

import __comptime__;

pure fn run(ct: __Comptime__, k: . -> __Checked_term__, value: __Checked_term__) -> __Checked_term__ {
  __structural_recur__(ct)[__Type__][__Checked_term__][__Checked_term__](
    , __type_unit__(ct)
    , value
    , .(
        , recur: (__Type__ & __Checked_term__) -> __Checked_term__
        , _fuel: __Type__
        , _input: __Checked_term__
        ) -> __Checked_term__ { recur(__type_unit__(ct), k(())) }
    )
}

pure fn reenter(ct: __Comptime__, value: __Checked_term__) -> __Checked_term__ {
  run(
    , ct
    , .(_outer: .) -> __Checked_term__ {
        run(ct, .(_inner: .) -> __Checked_term__ { value }, value)
      }
    , value
    )
}

pub pure fn reentrant_checked(
  , ct: __Comptime__
  , _source: __Type__
  , value: __Checked_term__
  , _target: .
  ) -> __Checked_term__ { reenter(ct, value) }

pub macro reentrant : [Source] Source -> [Target] Target { impl reentrant_checked; };
"#
            .to_owned(),
        );
        files.insert(
            root.join("src/app/main.kio"),
            "mod app/main;\n\nimport macros {macro reentrant}\n\nfn idle() -> . { () }\n"
                .to_owned(),
        );
        Session::new_in_memory(root, files)
    }

    #[test]
    fn imported_operator_module_loads_and_supports_bare_query() {
        let mut session = imported_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let query = Command::Expr("? () : ()".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(query.output.contains("? () : () : ."), "{}", query.output);
        assert!(!query.output.contains("not a name or a Kio expression"));

        let doc = Command::Doc("run".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(doc.output.contains("? () : ()"), "{}", doc.output);
        assert!(!doc.output.contains("@source"), "{}", doc.output);
    }

    #[test]
    fn normalize_renders_structural_fault_as_totality() {
        let mut session = structural_totality_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let result = Command::Normalize("reentrant(())[.]".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            result.output.starts_with(
                "error[totality-error]  compile-time evaluation failed its Totality check:"
            ),
            "{}",
            result.output
        );
        assert!(
            result.output.contains("root=1, current=1, next=1"),
            "{}",
            result.output
        );
        assert!(!result.output.contains("pkg does not type-check"));
    }

    #[test]
    fn normalize_tries_a_slash_operator_expression_before_the_fqn_hint() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let result = Command::Normalize("left/value.item".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert_eq!(result.output, "<closure app/value.item()>");
        assert!(
            !result.output.contains("looks like a qualified name"),
            "a valid slash-operator expression was rejected as an FQN: {}",
            result.output
        );
        assert!(
            !result.output.contains("not a name or a Kio expression"),
            "the valid expression reached the invalid-input fallback: {}",
            result.output
        );
    }

    #[test]
    fn normalize_fqn_suggests_entity_views_without_denying_name_shape() {
        let mut session = imported_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let actual = Command::Normalize("app/syntax.choose".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert!(actual.contains("looks like a qualified name"), "{actual}");
        assert!(actual.contains(":signature app/syntax.choose"), "{actual}");
        assert!(!actual.contains("is not a name"), "{actual}");
    }

    #[test]
    fn type_prefers_a_resolvable_fqn_over_the_same_slash_operator_shape() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let expected = cmd_type_name(&session, "left/value.item", Palette::plain());
        assert!(
            !expected.contains("did not resolve"),
            "test FQN did not resolve: {expected}"
        );
        let actual = Command::Type("left/value.item".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert_eq!(actual, expected);
    }

    #[test]
    fn type_falls_back_from_an_unresolved_fqn_shape_to_a_slash_expression() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let actual = Command::Type("other/value.item".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert!(
            actual.starts_with("other/value.item : "),
            "unresolved FQN shape did not reach the expression branch: {actual}"
        );
        assert!(!actual.contains("did not resolve"), "{actual}");
    }

    #[test]
    fn type_falls_back_from_an_unresolved_slash_only_shape_to_an_expression() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let actual = Command::Type("left/other".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert_eq!(actual, "left/other : . -> .");
    }

    #[test]
    fn type_prefers_a_loaded_module_over_the_same_slash_expression_shape() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let actual = Command::Type("left/value".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert_eq!(
            actual,
            "`left/value` is a module, not a value — `:ls left/value` lists its items"
        );
    }

    #[test]
    fn color_the_reported_label_in_every_expression_command() {
        let (_root, mut session) = session_with_analysis("pkg/main", "mod pkg/main;");
        let mut prompt = super::super::Prompt::default();
        for command in [
            Command::Type("1e12".into()),
            Command::Normalize("1e12".into()),
            Command::Pure("1e12".into()),
        ] {
            for palette in [Palette::ansi(), Palette::truecolor()] {
                let answer = command.run(&mut session, &mut prompt, palette).output;
                assert!(
                    answer.contains("\x1b[1;31merror[parse-error]\x1b[0m"),
                    "{answer:?}"
                );
            }
        }
    }

    #[test]
    fn control_characters_in_rejected_input_remain_inert() {
        let (_root, mut session) = session_with_analysis("pkg/main", "mod pkg/main;");
        let mut prompt = super::super::Prompt::default();
        for palette in [Palette::plain(), Palette::ansi()] {
            let answer = Command::Type("\x1b[2J\u{9b}0m".into())
                .run(&mut session, &mut prompt, palette)
                .output;
            assert!(
                !answer.contains("\x1b[2J") && !answer.contains('\u{9b}'),
                "{answer:?}"
            );
            assert!(answer.contains("error[parse-error]"), "{answer:?}");
        }
    }

    #[test]
    fn label_type_errors_like_viewer() {
        let error = ReplExprQueryError::Query(ExprQueryError::TypeError("type mismatch".into()));
        assert_eq!(
            render_expr_error(&error, Palette::plain()),
            "error[type-error]  type mismatch"
        );
    }

    #[test]
    fn literal_hint_uses_a_local_spelling_for_the_annotation() {
        let session = session_with(&[
            ("syntax", "mod syntax; pub lit word = 1;"),
            ("main", "mod main; import syntax { lit word as message; }"),
        ]);
        let hint = cmd_type_name(&session, "message", Palette::plain());
        assert!(
            hint.contains("message[Type]") && !hint.contains("syntax.word["),
            "{hint}"
        );
        let qualified = cmd_type_name(&session, "syntax.word", Palette::plain());
        assert!(
            qualified.contains("square brackets") && !qualified.contains("syntax.word["),
            "{qualified}"
        );
    }

    #[test]
    fn type_treats_alias_qualified_value_path_as_an_expression() {
        let mut session = slash_operator_session();
        let loaded = Command::Enter("app/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.contains("entered app/main"),
            "{}",
            loaded.output
        );

        let actual = Command::Type("value.item".to_owned())
            .run(
                &mut session,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert_eq!(actual, "value.item : . -> .");
    }

    #[test]
    fn load_plan_uses_one_analysis_source_snapshot() {
        let root = tempfile::tempdir().expect("temporary package root");
        std::fs::write(
            root.path().join("app.pkg.kio"),
            "pkg app;\n\nbridge {\n  app/**;\n}\n",
        )
        .expect("pkg file");
        let module_dir = root.path().join("src/app");
        std::fs::create_dir_all(&module_dir).expect("mod directory");
        let provider_path = module_dir.join("syntax.kio");
        std::fs::write(
            &provider_path,
            "mod app/syntax;\npub fn choose(left: ., right: .) -> . { left }\npub op ? _ : _ { impl choose }\n",
        )
        .expect("provider module");
        std::fs::write(
            module_dir.join("main.kio"),
            "mod app/main;\nimport app/syntax {op ? _ : _}\npub fn run() -> . { ? () : () }\n",
        )
        .expect("consumer module");
        let mut session = Session::new(root.path().to_path_buf());
        session.refresh().expect("pkg analysis");

        std::fs::write(
            provider_path,
            "mod app/syntax;\npub fn choose(left: ., right: .) -> . { left }\npub op ? _ ! _ { impl choose; };\n",
        )
        .expect("provider changed after analysis");
        let staged = session
            .plan_load("app/main")
            .expect("snapshot-consistent load plan");
        assert!(staged.iter().any(|module| module.path == "app/main"));
        assert!(staged.iter().any(|module| module.path == "app/syntax"));
    }

    #[test]
    fn every_synonym_parses_in_both_directions() {
        // :q / :quit
        assert_eq!(parse_command(":q"), Ok(Command::Quit));
        assert_eq!(parse_command(":quit"), Ok(Command::Quit));
        // :h / :? / :help — help carries two short forms
        assert_eq!(parse_command(":h"), Ok(Command::Help));
        assert_eq!(parse_command(":?"), Ok(Command::Help));
        assert_eq!(parse_command(":help"), Ok(Command::Help));
        // :t / :type
        assert!(matches!(parse_command(":t x"), Ok(Command::Type(_))));
        assert!(matches!(parse_command(":type x"), Ok(Command::Type(_))));
        // :sig / :signature
        assert!(matches!(parse_command(":sig x"), Ok(Command::Signature(_))));
        assert!(matches!(
            parse_command(":signature x"),
            Ok(Command::Signature(_))
        ));
        // :src / :source
        assert!(matches!(parse_command(":src x"), Ok(Command::Source(_))));
        assert!(matches!(parse_command(":source x"), Ok(Command::Source(_))));
        // :ls / :list — both with and without an argument
        assert!(matches!(
            parse_command(":ls x"),
            Ok(Command::Ls {
                module: Some(_),
                verbose: false
            })
        ));
        assert!(matches!(
            parse_command(":list x"),
            Ok(Command::Ls {
                module: Some(_),
                verbose: false
            })
        ));
        assert!(matches!(
            parse_command(":ls"),
            Ok(Command::Ls {
                module: None,
                verbose: false
            })
        ));
        assert!(matches!(
            parse_command(":list"),
            Ok(Command::Ls {
                module: None,
                verbose: false
            })
        ));
        // :mods / :modules
        assert_eq!(parse_command(":mods"), Ok(Command::Mods));
        assert_eq!(parse_command(":modules"), Ok(Command::Mods));
        // :refs / :references
        assert!(matches!(parse_command(":refs x"), Ok(Command::Refs(_))));
        assert!(matches!(
            parse_command(":references x"),
            Ok(Command::Refs(_))
        ));
    }

    #[test]
    fn parse_rejects_missing_argument() {
        assert!(parse_command(":enter").is_err());
        assert!(parse_command(":t").is_err());
        assert!(parse_command(":pure").is_err());
        assert!(parse_command(":refs").is_err());
    }

    #[test]
    fn missing_argument_renders_per_command_usage_hint() {
        // `:doc` and `:t` (and the others) get a per-command usage
        // hint instead of a generic "see `:help`" pointer.
        let err = parse_command(":doc").expect_err("empty :doc is an error");
        assert!(err.0.contains("Usage: :doc"), "got: {}", err.0);
        let err = parse_command(":t").expect_err("empty :t is an error");
        assert!(err.0.contains("Usage: :t"), "got: {}", err.0);
        let err = parse_command(":pure").expect_err("empty :pure is an error");
        assert!(err.0.contains("Usage: :pure"), "got: {}", err.0);
        let err = parse_command(":signature").expect_err("empty :signature is an error");
        assert!(err.0.contains("Usage: :signature"), "got: {}", err.0);
        let err = parse_command(":normalize").expect_err("empty :normalize is an error");
        assert!(err.0.contains("Usage: :normalize"), "got: {}", err.0);
    }

    #[test]
    fn parse_rejects_argument_for_no_arg_command() {
        assert!(parse_command(":mods extra").is_err());
        assert!(parse_command(":help extra").is_err());
        assert!(parse_command(":quit now").is_err());
        assert!(parse_command(":scope extra").is_err());
    }

    #[test]
    fn parse_scope_command() {
        assert_eq!(
            parse_command(":scope"),
            Ok(Command::Scope { verbose: false })
        );
        assert_eq!(
            parse_command(":scope -v"),
            Ok(Command::Scope { verbose: true })
        );
    }

    #[test]
    fn parse_ls_verbose_flag() {
        // `-v` is recognised in any position and strips from the
        // module argument.
        assert_eq!(
            parse_command(":ls -v"),
            Ok(Command::Ls {
                module: None,
                verbose: true
            })
        );
        assert_eq!(
            parse_command(":ls -v demo/main"),
            Ok(Command::Ls {
                module: Some("demo/main".to_owned()),
                verbose: true
            })
        );
        assert_eq!(
            parse_command(":ls demo/main -v"),
            Ok(Command::Ls {
                module: Some("demo/main".to_owned()),
                verbose: true
            })
        );
    }

    #[test]
    fn parse_rejects_unknown_command() {
        assert!(parse_command(":frobnicate").is_err());
    }

    #[test]
    fn parse_tolerates_leading_and_trailing_whitespace() {
        assert_eq!(
            parse_command("   :enter pkg/a   "),
            Ok(Command::Enter("pkg/a".to_owned()))
        );
    }

    #[test]
    fn parse_empty_colon_is_error() {
        assert!(parse_command(":").is_err());
    }

    // ── synonym table ────────────────────────────────────────────────────────

    #[test]
    fn canonical_name_folds_synonyms() {
        assert_eq!(canonical_name("leave"), "leave");
        assert_eq!(canonical_name("type"), "t");
        assert_eq!(canonical_name("sig"), "signature");
        assert_eq!(canonical_name("src"), "source");
        assert_eq!(canonical_name("modules"), "mods");
        assert_eq!(canonical_name("references"), "refs");
        assert_eq!(canonical_name("norm"), "normalize");
        // Already canonical maps to itself.
        assert_eq!(canonical_name("enter"), "enter");
        assert_eq!(canonical_name("t"), "t");
        assert_eq!(canonical_name("signature"), "signature");
        assert_eq!(canonical_name("source"), "source");
    }

    #[test]
    fn all_command_spellings_includes_both_forms() {
        let v = all_command_spellings();
        assert!(v.contains(&":enter".to_owned()));
        assert!(v.contains(&":leave".to_owned()));
        assert!(v.contains(&":references".to_owned()));
        assert!(v.contains(&":refs".to_owned()));
        // The new query-trio short forms tab-complete.
        assert!(v.contains(&":signature".to_owned()));
        assert!(v.contains(&":sig".to_owned()));
        assert!(v.contains(&":source".to_owned()));
        assert!(v.contains(&":src".to_owned()));
        // `:normalize` and its `:norm` short form tab-complete.
        assert!(v.contains(&":normalize".to_owned()));
        assert!(v.contains(&":norm".to_owned()));
        // `:help`'s two short forms — `:h` and `:?` — both tab-complete.
        assert!(v.contains(&":help".to_owned()));
        assert!(v.contains(&":h".to_owned()));
        assert!(v.contains(&":?".to_owned()));
    }

    // ── completion shape table ───────────────────────────────────────────────

    #[test]
    fn completion_shape_classifies_canonical_commands() {
        // Module-path arguments.
        assert_eq!(completion_shape("enter"), CompletionShape::ModulePath);
        assert_eq!(completion_shape("leave"), CompletionShape::None);
        assert_eq!(completion_shape("ls"), CompletionShape::ModulePath);
        // Named-item views that also resolve operator tokens.
        assert_eq!(completion_shape("signature"), CompletionShape::NameFqnOrOp);
        assert_eq!(completion_shape("source"), CompletionShape::NameFqnOrOp);
        assert_eq!(completion_shape("doc"), CompletionShape::NameFqnOpOrBuiltin);
        // Name / FQN arguments without operators.
        assert_eq!(completion_shape("t"), CompletionShape::NameOrFqn);
        assert_eq!(completion_shape("pure"), CompletionShape::NameOrFqn);
        assert_eq!(
            completion_shape("which"),
            CompletionShape::NameFqnOpOrBuiltin
        );
        assert_eq!(completion_shape("refs"), CompletionShape::NameFqnOrOp);
        // Expression argument.
        assert_eq!(completion_shape("normalize"), CompletionShape::Expression);
        // No-argument commands.
        assert_eq!(completion_shape("mods"), CompletionShape::None);
        assert_eq!(completion_shape("help"), CompletionShape::None);
        assert_eq!(completion_shape("reset"), CompletionShape::None);
        assert_eq!(completion_shape("quit"), CompletionShape::None);
        assert_eq!(completion_shape("scope"), CompletionShape::None);
    }

    #[test]
    fn completion_shape_unknown_command_completes_nothing() {
        // An unrecognized canonical name (the completer reaches this
        // when the user typed a command that doesn't exist) yields
        // `None` — there is nothing sensible to complete.
        assert_eq!(completion_shape("frobnicate"), CompletionShape::None);
    }

    #[test]
    fn completion_shape_after_canonical_name_folds_synonyms() {
        // Synonyms must fold through `canonical_name` before the shape
        // lookup: `:list` → `ls` → ModulePath, `:sig` → `signature` →
        // NameFqnOrOp, `:references` → `refs` → NameOrFqn.
        assert_eq!(
            completion_shape(canonical_name("list")),
            CompletionShape::ModulePath
        );
        assert_eq!(
            completion_shape(canonical_name("sig")),
            CompletionShape::NameFqnOrOp
        );
        assert_eq!(
            completion_shape(canonical_name("src")),
            CompletionShape::NameFqnOrOp
        );
        assert_eq!(
            completion_shape(canonical_name("type")),
            CompletionShape::NameOrFqn
        );
        assert_eq!(
            completion_shape(canonical_name("references")),
            CompletionShape::NameFqnOrOp
        );
        assert_eq!(
            completion_shape(canonical_name("modules")),
            CompletionShape::None
        );
    }

    // ── handler smoke tests ──────────────────────────────────────────────────

    #[test]
    fn expression_totality_error_has_a_distinct_renderer() {
        let error = ReplExprQueryError::Totality(
            "recursive call did not descend (root=1, current=1, next=1)".to_owned(),
        );
        let rendered = render_expr_error(&error, Palette::plain());
        assert!(rendered.starts_with(
            "error[totality-error]  compile-time evaluation failed its Totality check:"
        ));
        assert!(!rendered.contains("pkg does not type-check"));
    }

    #[test]
    fn package_error_text_cannot_impersonate_totality() {
        let error = ReplExprQueryError::Query(ExprQueryError::PackageError(
            "compile-time evaluation failed its Totality check: ordinary package failure"
                .to_owned(),
        ));
        let rendered = render_expr_error(&error, Palette::plain());
        assert!(rendered.starts_with("the package does not type-check:"));
        assert!(rendered.contains("ordinary package failure"));
    }

    fn session_with(modules: &[(&str, &str)]) -> Session {
        // Build a session by staging modules directly (no disk /
        // analysis). The handlers under test here (`:t`, `:doc`,
        // `:source`, `:ls`, `:mods`, `:which`) read only the parsed
        // ASTs, so a hand-staged session exercises them. `:refs` uses
        // `session_with_analysis` below because it reads cached source.
        let mut s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        for (path, src) in modules {
            let module = crate::pass::parser::parse(src).expect("test module parses");
            let staged = StagedModule {
                path: (*path).to_owned(),
                file_path: std::path::PathBuf::from(format!("/tmp/{path}.kio")),
                module,
            };
            s.commit_load(path, &[staged]);
        }
        s
    }

    fn session_with_analysis(path: &str, source: &str) -> (tempfile::TempDir, Session) {
        let root = tempfile::tempdir().expect("temporary package root");
        let package = path.split('/').next().expect("pkg segment");
        std::fs::write(
            root.path().join(format!("{package}.pkg.kio")),
            format!("pkg {package};\n\nbridge {{\n  {package}/**;\n}}\n"),
        )
        .expect("pkg file");
        let file_path = root.path().join(format!("src/{path}.kio"));
        std::fs::create_dir_all(file_path.parent().expect("mod parent")).expect("mod directory");
        std::fs::write(&file_path, source).expect("mod source");

        let module = crate::pass::parser::parse(source).expect("test module parses");
        let staged = StagedModule {
            path: path.to_owned(),
            file_path,
            module,
        };
        let mut session = Session::new(root.path().to_path_buf());
        session.commit_load(path, &[staged]);
        session.refresh().expect("pkg analysis");
        (root, session)
    }

    #[test]
    fn cmd_type_renders_fn_type() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn add(x: . , y: .) -> . { () }\n")]);
        let out = cmd_type_name(&s, "add", Palette::plain());
        assert!(out.contains("add :"), "got: {out}");
    }

    #[test]
    fn cmd_type_reports_type_level_name_with_kind_aware_error() {
        // `:t` on a `type` is a kind-aware error — the same message
        // shape `kio doc check` produces for `@type`.
        let s = session_with(&[("pkg/a", "mod pkg/a;\ntype Same[A] = A;\n")]);
        let out = cmd_type_name(&s, "Same", Palette::plain());
        assert!(out.contains("type alias"), "got: {out}");
        assert!(out.contains("value binding"), "got: {out}");
    }

    #[test]
    fn cmd_type_reports_compact_owner_as_type_alias() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\npub type Color = { Red: .; Green: .; };\n",
        )]);
        let out = cmd_type_name(&s, "Color", Palette::plain());
        assert!(out.contains("type alias"), "got: {out}");
        assert!(out.contains("value binding"), "got: {out}");
    }

    #[test]
    fn variadic_operator_queries_report_current_binding_kind() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
fn seed() -> . { () }
fn step(x: ., y: .) -> . { x }
op_var [* *] { foldr step seed; };
",
        )]);
        let grammar = "op_var [* *]";
        assert_eq!(
            cmd_type_name(&s, grammar, Palette::plain()),
            "`op_var [* *]` is a variadic operator binding — use `:source op_var [* *]`"
        );
        assert_eq!(
            cmd_pure_name(&s, grammar),
            "`op_var [* *]` is a variadic operator binding; `:pure` expects an executable value binding (fn or host fn)"
        );
    }

    #[test]
    fn cmd_pure_uses_declaration_metadata_and_compiler_pure_context() {
        let (_root, mut session) = session_with_analysis(
            "pkg/a",
            "mod pkg/a;
host type Text role(str);
host fn emit(value: Text) -> .;
pure fn identity(x: .) -> . { x }
fn unrestricted(x: .) -> . { x }
type Alias = .;
",
        );

        let cases = [
            ("()", "pure"),
            ("() // trailing comment", "pure"),
            ("identity", "pure"),
            ("pkg/a.identity", "pure"),
            ("identity(())", "pure"),
            ("unrestricted", "impure"),
            ("unrestricted(())", "impure"),
            ("emit", "impure"),
            ("emit(\"seen\")", "impure"),
            (".(x: .) { x }", "pure"),
            ("(.(x: .) { x })(())", "pure"),
            (".(_x: .) { emit(\"captured\") }", "impure"),
        ];
        for (query, expected) in cases {
            assert_eq!(cmd_pure(&mut session, query), expected, "for `{query}`");
        }

        let escaped = cmd_pure(&mut session, "(); () } fn injected() { emit(\"seen\")");
        assert_ne!(escaped, "pure", "wrapper escape must not earn a verdict");
        assert_ne!(escaped, "impure", "wrapper escape must not earn a verdict");

        assert_eq!(
            cmd_pure(&mut session, "Alias"),
            "`Alias` is a type alias; `:pure` expects an executable value binding (fn or host fn)"
        );
    }

    #[test]
    fn cmd_pure_preserves_invalid_input_and_no_module_diagnostics() {
        let (_root, mut session) =
            session_with_analysis("pkg/a", "mod pkg/a;\npure fn identity(x: .) -> . { x }\n");
        let invalid = cmd_pure(&mut session, "missing(())");
        assert_ne!(invalid, "pure");
        assert_ne!(invalid, "impure");
        assert!(invalid.contains("missing"), "got: {invalid}");
        assert!(!invalid.contains("_expr_"), "got: {invalid}");

        let malformed = cmd_pure(&mut session, "(");
        assert_ne!(malformed, "pure");
        assert_ne!(malformed, "impure");
        assert!(!malformed.contains("_expr_"), "got: {malformed}");

        let mut no_module = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        let diagnostic = cmd_pure(&mut no_module, "()");
        assert!(
            diagnostic.contains("no current module"),
            "got: {diagnostic}"
        );
    }

    #[test]
    fn alias_declaration_commands_keep_local_imported_and_qualified_selectors() {
        let provider = concat!(
            "mod pkg/api; pub fn field() -> . { () } pub type { Original: .; }\n",
            "/// The field alias.\n",
            "pub type Field = Original;\n",
        );
        for modules in [
            vec![("pkg/api", provider)],
            vec![
                ("pkg/api", provider),
                (
                    "pkg/main",
                    "mod pkg/main; import pkg/api {fn field; type Field}",
                ),
            ],
        ] {
            let mut session = session_with(&modules);
            for selector in ["Field", "pkg/api.Field"] {
                for command in ["signature", "source"] {
                    let output = parse_command(&format!(":{command} {selector}"))
                        .unwrap()
                        .run(
                            &mut session,
                            &mut crate::repl_core::Prompt::default(),
                            Palette::plain(),
                        )
                        .output;
                    assert_eq!(output, "pub type Field = Original;");
                }
                let output = parse_command(&format!(":doc {selector}"))
                    .unwrap()
                    .run(
                        &mut session,
                        &mut crate::repl_core::Prompt::default(),
                        Palette::plain(),
                    )
                    .output;
                assert!(output.contains("The field alias."), "{output}");
                assert!(output.contains("pub type Field = Original;"), "{output}");
            }
            assert!(cmd_signature(&session, "field", Palette::plain()).starts_with("pub fn field"));
            assert!(resolve_name(&session, "Field").is_some());
        }
        assert!(matches!(
            classify_input("{field}"),
            Some(InputKind::Compound(_))
        ));
        assert_eq!(doc_parse("{field}"), None);
    }

    #[test]
    fn alias_refs_do_not_select_the_lowercase_function() {
        let (_root, session) = session_with_analysis(
            "pkg/api",
            concat!(
                "mod pkg/api; type { Original: .; }\n",
                "fn field() -> . { () }\n",
                "type Field = Original;\n",
            ),
        );
        let references = cmd_refs(&session, "Field");
        assert!(references.contains("in type Field"), "{references}");
        assert!(!references.contains("in fn field"), "{references}");
        assert_eq!(references.lines().count(), 2, "{references}");
    }

    #[test]
    fn cmd_signature_prints_fn_header() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn add(x: ., y: .) -> . { x }\n")]);
        let out = cmd_signature(&s, "add", Palette::plain());
        // The declaration header — no body.
        assert!(out.contains("fn add"), "got: {out}");
        assert!(!out.contains('{'), "got: {out}");
    }

    #[test]
    fn named_views_select_exact_rec_group_member() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
rec(loop) {
/// First member docs.
fn first(value: First) -> First { value };
/// Second member docs.
fn second(value: Second) -> Second { value }
}
",
        )]);

        let signature = cmd_signature(&s, "second", Palette::plain());
        assert!(signature.contains("fn second"), "got: {signature}");
        assert!(!signature.contains("fn first"), "got: {signature}");

        let ty = cmd_type_name(&s, "second", Palette::plain());
        assert!(ty.contains("second :"), "got: {ty}");
        assert!(ty.contains("Second"), "got: {ty}");
        assert!(!ty.contains("First"), "got: {ty}");

        let doc = cmd_doc(&s, "second", Palette::plain());
        assert!(doc.contains("Second member docs"), "got: {doc}");
        assert!(!doc.contains("First member docs"), "got: {doc}");
        assert!(doc.contains("fn second"), "got: {doc}");

        let source = cmd_source(&s, "second", Palette::plain());
        assert!(source.contains("fn second"), "got: {source}");
        assert!(!source.contains("fn first"), "got: {source}");
    }

    #[test]
    fn named_views_select_exact_type_rec_group_member_by_bare_name_and_fqn() {
        let mut s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
rec {
/// First member docs.
type First = Second;
/// Second member docs.
type { Second: First { mk; get; }; };
}
",
        )]);

        for name in ["Second", "pkg/a.Second"] {
            let signature = cmd_signature(&s, name, Palette::plain());
            assert!(signature.contains("Second: First"), "got: {signature}");
            assert!(signature.contains("rec {"), "got: {signature}");
            assert!(signature.contains("type First ="), "got: {signature}");

            let doc = cmd_doc(&s, name, Palette::plain());
            assert!(doc.contains("Second member docs"), "got: {doc}");
            assert!(!doc.contains("First member docs"), "got: {doc}");
            assert!(doc.contains("Second: First"), "got: {doc}");

            let source = cmd_source(&s, name, Palette::plain());
            assert!(source.contains("Second: First"), "got: {source}");
            assert!(source.contains("rec {"), "got: {source}");
            assert!(source.contains("type First ="), "got: {source}");
        }

        for (name, kind) in [("First", "type alias"), ("pkg/a.Second", "nominal type")] {
            let purity = cmd_pure(&mut s, name);
            assert!(purity.contains(kind), "got: {purity}");
            assert!(purity.contains("executable value binding"), "got: {purity}");
        }
    }

    #[test]
    fn cmd_signature_prints_type_level_header() {
        // `:signature` works on a type-level name too — it prints the
        // declaration header, no kind error (that is `:type`'s job).
        let s = session_with(&[("pkg/a", "mod pkg/a;\ntype Same[A] = A;\n")]);
        let out = cmd_signature(&s, "Same", Palette::plain());
        assert!(out.contains("type Same"), "got: {out}");
    }

    #[test]
    fn cmd_source_prints_declaration() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        let out = cmd_source(&s, "run", Palette::plain());
        assert!(out.contains("fn run"));
        assert!(out.contains('{'));
    }

    #[test]
    fn source_classifies_the_displayed_declaration_once() {
        use crate::tokens::TokenKind;
        let (_root, session) = session_with_analysis(
            "pkg/a",
            concat!(
                "mod pkg/a;\n",
                "fn local[A](x: A) -> A { x }\n",
                "/// Return the first argument.\n",
                "pub pure fn pick[A](x: A, _y: A) -> A { x }\n",
                "pub fn exposed[A](x: A) -> A { x }\n",
            ),
        );
        for name in ["local", "pick", "exposed"] {
            let plain = cmd_source(&session, name, Palette::plain());
            if name == "pick" {
                assert!(
                    plain.starts_with("/// Return the first argument.\npub pure fn pick"),
                    "{plain}"
                );
            }
            for palette in [Palette::ansi(), Palette::truecolor()] {
                let display = cmd_source(&session, name, palette);
                for (token, kind) in [
                    (name, TokenKind::EntityNameFunction),
                    ("x", TokenKind::VariableParameter),
                    ("A", TokenKind::EntityNameType),
                ] {
                    let style = palette.style_for_kind(kind).unwrap();
                    assert!(
                        display.contains(&format!("{style}{token}\x1b[0m")),
                        "{display:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn cmd_source_resolves_operator_token() {
        // Named-item queries resolve the same complete tagged grammar.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\npub fn add(x: ., y: .) -> . { x }\nop _ + __ { impl add }\n",
        )]);
        let out = cmd_source(&s, "op _ + __", Palette::plain());
        assert!(out.contains("op _ + __ { impl add"), "got: {out}");
        assert!(!out.contains("unresolved"), "got: {out}");
    }

    #[test]
    fn cmd_signature_resolves_operator_token() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\npub fn add(x: ., y: .) -> . { x }\nop _ + __ { impl add }\n",
        )]);
        let out = cmd_signature(&s, "op _ + __", Palette::plain());
        assert!(out.contains("op _ + __ { impl add"), "got: {out}");
    }

    // ── :source preceding-comment block ─────────────────────────────────────

    #[test]
    fn preceding_comment_block_captures_line_comments() {
        let src = "mod pkg/a;
// a leading
// two-line note
pub fn run() -> . { () }
";
        let item_start = src.find("pub fn").expect("locate item");
        let prefix = preceding_comment_block(src, item_start);
        assert_eq!(prefix, "// a leading\n// two-line note");
    }

    #[test]
    fn preceding_comment_block_captures_doc_comments() {
        let src = "mod pkg/a;
/// One-line doc-comment.
pub fn run() -> . { () }
";
        let item_start = src.find("pub fn").expect("locate item");
        let prefix = preceding_comment_block(src, item_start);
        assert_eq!(prefix, "/// One-line doc-comment.");
    }

    #[test]
    fn preceding_comment_block_captures_mixed_runs() {
        // A run of mixed `//` and `///` lines is kept contiguous.
        let src = "mod pkg/a;
// note
/// doc
// more
pub fn run() -> . { () }
";
        let item_start = src.find("pub fn").expect("locate item");
        let prefix = preceding_comment_block(src, item_start);
        assert_eq!(prefix, "// note\n/// doc\n// more");
    }

    #[test]
    fn preceding_comment_block_stops_at_blank_line() {
        // A blank line above the comment block terminates the run —
        // the comment is NOT part of the item.
        let src = "mod pkg/a;
// far away, separated

pub fn run() -> . { () }
";
        let item_start = src.find("pub fn").expect("locate item");
        let prefix = preceding_comment_block(src, item_start);
        assert_eq!(prefix, "");
    }

    #[test]
    fn preceding_comment_block_stops_at_previous_code() {
        // The previous item's closing brace terminates the run.
        let src = "mod pkg/a;
pub fn first() -> . { () }
// attached to second
pub fn second() -> . { () }
";
        let item_start = src.find("pub fn second").expect("locate item");
        let prefix = preceding_comment_block(src, item_start);
        assert_eq!(prefix, "// attached to second");
    }

    #[test]
    fn preceding_comment_block_handles_no_preceding_comment() {
        let src = "mod pkg/a;\npub fn run() -> . { () }\n";
        let item_start = src.find("pub fn").expect("locate item");
        assert_eq!(preceding_comment_block(src, item_start), "");
    }

    #[test]
    fn browsing_an_unimported_module_preserves_the_current_scope() {
        let root = std::path::PathBuf::from("/demo");
        let mut saved = Session::new_in_memory(
            root.clone(),
            std::collections::BTreeMap::from([
                (
                    root.join("billing.kio"),
                    "mod billing; fn secret() -> . { () }".into(),
                ),
                (root.join("order.kio"), "mod order;".into()),
            ]),
        );
        saved.refresh().unwrap();
        let listing = cmd_ls(&saved, Some("billing"), false, Palette::Plain);
        assert!(listing.contains("secret"), "{listing}");
        assert!(saved.current().is_none());
        assert!(saved.is_empty());
        let staged = saved.plan_load("order").unwrap();
        saved.commit_load("order", &staged);
        assert_eq!(
            cmd_ls(&saved, Some("billing"), false, Palette::Plain),
            listing
        );
        assert_eq!(saved.current(), Some("order"));
        assert!(saved.module("billing").is_none());
        let mut prompt = crate::repl_core::Prompt::default();
        let mut saved = saved.refreshed().unwrap();
        saved.unload("order");
        prompt.define(&saved, "import billing as b;").unwrap();
        let scope = prompt.scope(&saved);
        assert_eq!(cmd_ls(scope, Some("b"), false, Palette::Plain), listing);
    }

    #[test]
    fn cmd_ls_lists_items() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\npub fn f() -> . { () }\ntype T[A] = A;\n",
        )]);
        let out = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert!(out.contains("pub fn f"));
        assert!(out.contains("type T"));
        // The terse listing elided a signature, so the `-v` footer
        // advertises the fuller view.
        assert!(
            out.contains(":ls -v"),
            "terse `:ls` should advertise `-v`, got:\n{out}"
        );
    }

    #[test]
    fn cmd_ls_verbose_renders_full_signatures() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn f(x: ., y: .) -> . { x }\n")]);
        let terse = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        // Terse: keyword + name only, no parameter list.
        assert!(terse.contains("pub fn f"), "got:\n{terse}");
        assert!(!terse.contains("x: ."), "terse elides params: {terse}");
        let verbose = cmd_ls(&s, Some("pkg/a"), true, Palette::plain());
        // Verbose: the full signature, with the parameter types.
        assert!(verbose.contains("x: ."), "verbose shows params:\n{verbose}");
        // And no footer — `-v` is already in effect.
        assert!(
            !verbose.contains(":ls -v"),
            "verbose suppresses the footer:\n{verbose}"
        );
    }

    #[test]
    fn cmd_ls_flattens_recursive_members_in_both_modes() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
rec(loop) {
fn first(value: .) -> . { recur second(value) };
pub fn second(value: .) -> . { recur first(value) }
}
",
        )]);

        let terse = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert!(terse.contains("fn first"), "got:\n{terse}");
        assert!(terse.contains("pub fn second"), "got:\n{terse}");
        assert!(!terse.contains("rec fn"), "got:\n{terse}");

        let verbose = cmd_ls(&s, Some("pkg/a"), true, Palette::plain());
        assert!(verbose.contains("fn first(value: .)"), "got:\n{verbose}");
        assert!(
            verbose.contains("pub fn second(value: .)"),
            "got:\n{verbose}"
        );
        assert!(!verbose.contains("rec(loop)"), "got:\n{verbose}");
        assert!(!verbose.contains("recur second(value)"), "got:\n{verbose}");
    }

    #[test]
    fn operator_listing_separates_and_highlights_visibility() {
        let source = include_str!(
            "../../../test-data/goldens/00_success/repl_operator_list_prefixes/workdir/demo.kio"
        );
        let s = session_with(&[("demo", source)]);
        for verbose in [false, true] {
            for output in [
                cmd_ls(&s, Some("demo"), verbose, Palette::plain()),
                cmd_scope(&s, verbose, Palette::plain()),
            ] {
                for declaration in [
                    "pub fn choose",
                    "pub op _ + _",
                    "pub op_var [* *]",
                    "pub(demo) op _ ++ _",
                    "pub(demo) op_var [! !]",
                    "op _ - _",
                    "op_var [% %]",
                ] {
                    assert!(output.contains(declaration), "{declaration}: {output}");
                }
            }
            for output in [
                cmd_ls(&s, Some("demo"), verbose, Palette::truecolor()),
                cmd_scope(&s, verbose, Palette::truecolor()),
            ] {
                for (prefix, grammar, keyword) in [
                    ("pub ", "op _ + _", "op"),
                    ("pub ", "op_var [* *]", "op_var"),
                    ("pub(demo) ", "op _ ++ _", "op"),
                    ("pub(demo) ", "op_var [! !]", "op_var"),
                ] {
                    let expected = highlight(&format!("{prefix}{grammar}"), Palette::truecolor());
                    let line = output
                        .lines()
                        .find(|line| line.contains(&expected))
                        .expect("highlighted public operator listing");
                    for token in ["pub", keyword] {
                        assert!(
                            line.contains(&format!("\x1b[38;2;229;192;123m{token}\x1b[0m")),
                            "{token}: {line:?}"
                        );
                    }
                }
                assert!(!output.contains("pubop") && !output.contains("pubop_var"));
            }
        }
    }

    #[test]
    fn cmd_ls_op_terse_shows_name_verbose_shows_pattern() {
        // Terse output retains the complete grammar; verbose output also
        // shows the callable clause.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
             fn cond(c: ., a: ., b: .) -> . { a }
             op _ ? _ : __ { impl cond; };
",
        )]);
        let terse = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert!(
            terse.contains("op _ ? _ : __"),
            "terse shows the name:
{terse}"
        );
        assert!(
            !terse.contains("impl cond"),
            "terse elides the callable clause:
{terse}"
        );
        assert!(
            terse.contains(":ls -v"),
            "terse `:ls` advertises `-v`:
{terse}"
        );
        let verbose = cmd_ls(&s, Some("pkg/a"), true, Palette::plain());
        assert!(
            verbose.contains("op _ ? _ : __ { impl cond"),
            "verbose shows the full pattern:
{verbose}"
        );
    }

    #[test]
    fn cmd_ls_no_footer_when_nothing_to_expand() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\nequiv same { (); () }\n")]);
        let out = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert!(
            !out.contains(":ls -v"),
            "no footer when nothing expands, got:\n{out}"
        );
    }

    #[test]
    fn cmd_ls_lists_each_anonymous_nominal() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
pub fn run() -> . { () }
type { Red: .; Green: .; };
",
        )]);
        let out = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        // Terse output lists names without rendering the anonymous container.
        assert!(
            !out.contains("{ … }"),
            "literal `{{ … }}` should not appear, got:\n{out}"
        );
        assert!(
            !out.contains("type {"),
            "terse output lists each nominal name, got:\n{out}"
        );
        // The entries surface individually.
        assert!(out.contains("type Red"), "got:\n{out}");
        assert!(out.contains("type Green"), "got:\n{out}");
    }

    fn assert_fragments_once_in_order(output: &str, fragments: &[&str]) {
        let mut remainder = output;
        for fragment in fragments {
            assert_eq!(
                output.matches(fragment).count(),
                1,
                "expected exactly one `{fragment}` in:\n{output}"
            );
            let start = remainder
                .find(fragment)
                .unwrap_or_else(|| panic!("`{fragment}` was out of order in:\n{output}"));
            remainder = &remainder[start + fragment.len()..];
        }
    }

    #[test]
    fn cmd_ls_preserves_anonymous_recursive_nominals_exactly_once_in_source_order() {
        let (_root, s) = session_with_analysis(
            "pkg/a",
            "mod pkg/a;
rec {
pub type { Left: Right; Right: Branch; };
pub type { Branch: Left { pub mk; pub get; }; };
}
",
        );

        let terse = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert_eq!(
            terse,
            "pkg/a:\n  pub type Left\n  pub type Right\n  pub type Branch\n\
             (… :ls -v for full signatures)"
        );

        let verbose = cmd_ls(&s, Some("pkg/a"), true, Palette::plain());
        assert_fragments_once_in_order(&verbose, &["Left: Right", "Right: Branch", "Branch: Left"]);
    }

    #[test]
    fn cmd_ls_preserves_compact_names_inside_a_type_rec_group() {
        let (_root, s) = session_with_analysis(
            "pkg/a",
            "mod pkg/a;
rec {
pub type Node = { Next: Tree; };
pub type { Tree: Node { pub mk; pub get; }; };
}
",
        );

        let terse = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert_eq!(
            terse,
            "pkg/a:\n  pub type Node\n  pub type Next\n  pub type Tree\n(… :ls -v for full signatures)"
        );

        let verbose = cmd_ls(&s, Some("pkg/a"), true, Palette::plain());
        assert_fragments_once_in_order(&verbose, &["pub type Node =", "Next: Tree", "Tree: Node"]);
    }

    #[test]
    fn cmd_ls_lists_named_compact_owner_and_entries() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\ntype Unit = .;\npub type Color = { Red: Unit; Green: Unit; };\n",
        )]);
        let out = cmd_ls(&s, Some("pkg/a"), false, Palette::plain());
        assert_fragments_once_in_order(&out, &["pub type Color", "pub type Red", "pub type Green"]);
    }

    #[test]
    fn cmd_ls_with_no_arg_lists_current_module() {
        // `:ls` with no argument lists the current module — pkg/a was
        // loaded last, so it is current.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn f() -> . { () }\n")]);
        let out = cmd_ls(&s, None, false, Palette::plain());
        assert!(out.contains("pkg/a"), "got: {out}");
        assert!(out.contains("pub fn f"), "got: {out}");
    }

    #[test]
    fn cmd_ls_with_no_arg_and_no_current_module_diagnoses() {
        // `:ls` with no argument and no current module prints the
        // "no current module" diagnostic.
        let s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        let out = cmd_ls(&s, None, false, Palette::plain());
        assert!(out.contains("no current module"), "got: {out}");
    }

    #[test]
    fn cmd_mods_marks_current() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\n"), ("pkg/b", "mod pkg/b;\n")]);
        let out = cmd_mods(&s);
        // pkg/b was loaded last → current → starred.
        assert!(out.contains("* pkg/b"), "got: {out}");
        assert!(out.contains("  pkg/a"), "got: {out}");
    }

    #[test]
    fn cmd_scope_lists_declared_imports_operators_aliases_intrinsics_and_comptime() {
        // A module with one of each: a declared `fn`, a selective
        // import, an operator binding, a module alias, `import
        // __intrinsics__;`, and `import __comptime__;`. `:scope` lists
        // each under its section header.
        let s = session_with(&[
            ("pkg/other", "mod pkg/other;\npub fn callee() -> . { () }\n"),
            (
                "pkg/a",
                "mod pkg/a;
import __intrinsics__;
import __comptime__;
import pkg/other {fn callee}
import pkg/other as o;
pub fn run() -> . { callee() }
fn add(x: ., y: .) -> . { x }
op _ + __ { impl add }
",
            ),
        ]);
        let out = cmd_scope(&s, false, Palette::plain());
        assert!(out.contains("scope of pkg/a"), "got:\n{out}");
        // (1) declared items
        assert!(out.contains("declared:"), "got:\n{out}");
        assert!(out.contains("pub fn run"), "got:\n{out}");
        assert!(out.contains("fn add"), "got:\n{out}");
        // (2) imported names, grouped by source module
        assert!(out.contains("imported:"), "got:\n{out}");
        assert!(out.contains("from pkg/other:"), "got:\n{out}");
        assert!(out.contains("callee"), "got:\n{out}");
        // (3) operator bindings — listed by their complete tagged grammar
        assert!(out.contains("operators: op _ + __"), "got:\n{out}");
        // (4) module aliases
        assert!(out.contains("module aliases:"), "got:\n{out}");
        assert!(out.contains("o -> pkg/other"), "got:\n{out}");
        // (5) intrinsics and (6) comptime
        assert!(out.contains("intrinsics: in scope"), "got:\n{out}");
        assert!(out.contains("comptime: in scope"), "got:\n{out}");
    }

    #[test]
    fn cmd_scope_minimal_module_has_builtins_not_in_scope() {
        // A module with nothing imported and no builtin modules shows
        // only its declared section plus the builtin status lines in the
        // not-in-scope form.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn f() -> . { () }\n")]);
        let out = cmd_scope(&s, false, Palette::plain());
        assert!(out.contains("scope of pkg/a"), "got:\n{out}");
        assert!(out.contains("pub fn f"), "got:\n{out}");
        assert!(out.contains("intrinsics: not in scope"), "got:\n{out}");
        assert!(out.contains("comptime: not in scope"), "got:\n{out}");
        // No `imported:` / `operators:` / `module aliases:` sections
        // are emitted when their lists are empty.
        assert!(!out.contains("imported:"), "got:\n{out}");
        assert!(!out.contains("operators:"), "got:\n{out}");
        assert!(!out.contains("module aliases:"), "got:\n{out}");
    }

    #[test]
    fn cmd_scope_without_current_module_diagnoses() {
        let s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        let out = cmd_scope(&s, false, Palette::plain());
        assert!(out.contains("no current module"), "got:\n{out}");
    }

    #[test]
    fn cmd_which_finds_declaring_module() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn helper() -> . { () }\n")]);
        assert_eq!(cmd_which(&s, "helper"), "pkg/a.helper");
    }

    #[test]
    fn cmd_which_finds_private_item() {
        // A private (no `pub`) item is reachable via `:which` —
        // declarations are scanned, not exports.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
fn priv_helper() -> . { () }
pub fn run() -> . { () }
",
        )]);
        assert_eq!(cmd_which(&s, "priv_helper"), "pkg/a.priv_helper");
        assert_eq!(cmd_which(&s, "run"), "pkg/a.run");
    }

    #[test]
    fn cmd_which_reports_missing() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\n")]);
        assert!(cmd_which(&s, "nothere").contains("no loaded module"));
    }

    // ── builtin-module resolution ────────────────────────────────────────────

    #[test]
    fn cmd_which_reports_intrinsic_in_scope() {
        // When some loaded module declares `import __intrinsics__;`, the
        // intrinsic name resolves through `:which` to a scope-aware
        // diagnostic naming the providing module.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\nimport __intrinsics__;\npub fn run() -> . { () }\n",
        )]);
        let out = cmd_which(&s, "__left__");
        assert!(
            out.contains("intrinsic in scope"),
            "expected intrinsic-in-scope shape, got:\n{out}"
        );
        assert!(
            out.contains("pkg/a"),
            "should name the providing module, got:\n{out}"
        );
    }

    #[test]
    fn cmd_which_unknown_double_underscore_name_falls_through_to_unresolved() {
        // A name that isn't in the canonical intrinsics list still
        // gets the "no loaded module declares" diagnostic, even when
        // intrinsics are in scope.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\nimport __intrinsics__;\npub fn run() -> . { () }\n",
        )]);
        let out = cmd_which(&s, "__not_an_intrinsic__");
        assert!(out.contains("no loaded module"), "got:\n{out}");
    }

    #[test]
    fn cmd_doc_renders_intrinsic_type_scheme() {
        // `:doc __left__` (in a module that `import __intrinsics__;`)
        // renders the intrinsic's scope provenance plus its type
        // scheme.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\nimport __intrinsics__;\npub fn run() -> . { () }\n",
        )]);
        let out = cmd_doc(&s, "__left__", Palette::plain());
        assert!(
            out.contains("intrinsic in scope"),
            "should explain provenance, got:\n{out}"
        );
        // The scheme of `__left__` is `[A] [B] (x: A) -> A | B`.
        // `pretty_type` formats the sum and the arrow; the scheme's
        // `a | b` return is the most stable substring.
        assert!(
            out.contains("__left__"),
            "should label the type with the intrinsic name, got:\n{out}"
        );
    }

    #[test]
    fn cmd_which_reports_comptime_in_scope() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\nimport __comptime__;\npub fn run() -> . { () }\n",
        )]);
        let out = cmd_which(&s, "__reflect_type__");
        assert!(
            out.contains("compile-time helper in scope"),
            "expected comptime-in-scope shape, got:\n{out}"
        );
        assert!(
            out.contains("pkg/a"),
            "should name the providing module, got:\n{out}"
        );
    }

    #[test]
    fn cmd_doc_renders_comptime_type_and_value_docs() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\nimport __comptime__;\npub fn run() -> . { () }\n",
        )]);
        let type_out = cmd_doc(&s, "__Type__", Palette::plain());
        assert!(type_out.contains("type __Type__"), "got:\n{type_out}");
        assert!(
            type_out.contains("compile-time helper in scope"),
            "got:\n{type_out}"
        );
        let value_out = cmd_doc(&s, "__reflect_type__", Palette::plain());
        assert!(
            value_out.contains("__reflect_type__ :"),
            "got:\n{value_out}"
        );
        assert!(
            value_out.contains("Reflects a type argument"),
            "got:\n{value_out}"
        );
    }

    #[test]
    fn resolve_builtin_returns_none_when_not_in_scope() {
        // No `import __intrinsics__;` anywhere — the intrinsic name is
        // not in scope and resolution returns `None`.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        assert!(resolve_builtin(&s, "__left__").is_none());
        assert!(resolve_builtin(&s, "__reflect_type__").is_none());
    }

    #[test]
    fn resolve_builtin_prefers_current_module() {
        // Two loaded modules, one with `import __intrinsics__;` and the
        // current pointing at it — `resolve_builtin` reports the
        // current module as the provenance source.
        let s = session_with(&[
            ("pkg/other", "mod pkg/other;\nimport __intrinsics__;\n"),
            (
                "pkg/a",
                "mod pkg/a;\nimport __intrinsics__;\npub fn run() -> . { () }\n",
            ),
        ]);
        // `pkg/a` was loaded last → current.
        let builtin = resolve_builtin(&s, "__left__").expect("intrinsic in scope");
        assert_eq!(builtin.via_module.as_deref(), Some("pkg/a"));
    }

    #[test]
    fn cmd_doc_renders_doc_comment_and_signature() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\n/// Adds the unit to itself.\npub fn f() -> . { () }\n",
        )]);
        let out = cmd_doc(&s, "f", Palette::plain());
        assert!(out.contains("Adds the unit"), "got: {out}");
        assert!(out.contains("fn f"), "got: {out}");
    }

    #[test]
    fn terminal_doc_source_directives_retain_exact_generated_fence_context() {
        let module = crate::pass::parser::parse("mod app; import provider {macro selected} fn early(selected: . -> .) { selected(()); later(()) } macro later : . -> . { impl implementation; }; fn after() { later(()); selected(()) }").unwrap();
        let prose = "Before [`@source early`]\nBetween [`@source after`]\n```kio\nfn after() { later(()); selected(()) }\n```";
        let rewritten = render_doc_prose(prose, &module);
        let rendered = render_doc_for_terminal(
            &rewritten.text,
            Palette::truecolor(),
            Some(&module),
            &rewritten.source_tokens,
        );
        let style = Palette::truecolor()
            .style_for_kind(crate::tokens::TokenKind::EntityNameMacroReference)
            .unwrap();
        assert_eq!(
            rendered.matches(&format!("{style}later")).count(),
            1,
            "{rendered}"
        );
        assert_eq!(
            rendered.matches(&format!("{style}selected")).count(),
            1,
            "{rendered}"
        );
    }

    #[test]
    fn cmd_doc_renders_nominal_doc_comment() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
/// Wraps a unit value.
pub type { Wrapped: . { mk; get; }; };
",
        )]);
        let out = cmd_doc(&s, "Wrapped", Palette::plain());
        assert!(out.contains("Wraps a unit value"), "got: {out}");
        assert!(out.contains("Wrapped: ."), "got: {out}");
    }

    #[test]
    fn ordinary_nominal_queries_keep_the_written_owner() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\n/// The field type.\npub type { Field: .; };\n",
        )]);
        let doc = cmd_doc(&s, "Field", Palette::plain());
        assert!(doc.contains("pub type { Field: . }"), "{doc}");
        assert!(doc.contains("The field type."), "{doc}");
        assert!(resolve_declaration(&s, "Field").is_some());
        assert!(resolve_declaration(&s, "pkg/a.Field").is_some());
        assert!(resolve_declaration(&s, "{Field}").is_none());
        let signature = cmd_signature(&s, "Field", Palette::plain());
        assert!(signature.contains("pub type { Field: . }"), "{signature}");
        let ty = cmd_type_name(&s, "Field", Palette::plain());
        assert!(ty.contains("is a nominal type"), "{ty}");
        assert!(ty.contains("expects a value binding"), "{ty}");
        let purity = cmd_pure_name(&s, "Field");
        assert!(purity.contains("is a nominal type"), "{purity}");
        assert!(
            purity.contains("expects an executable value binding"),
            "{purity}"
        );
    }

    #[test]
    fn compact_nominal_references_keep_entry_contexts() {
        let (_root, session) = session_with_analysis(
            "pkg/a",
            "mod pkg/a; type { Red: .; Green: Red; } fn use_red(value: Red) -> Red { value }",
        );
        let references = cmd_refs(&session, "Red");
        assert!(references.contains("in type Red"), "{references}");
        assert!(references.contains("in type Green"), "{references}");
        assert!(references.contains("in fn use_red"), "{references}");
        let qualified = cmd_refs(&session, "pkg/a.Red");
        assert_eq!(references, qualified);
        let green = cmd_refs(&session, "Green");
        assert!(green.contains("in type Green"), "{green}");
        assert!(!green.contains("in fn use_red"), "{green}");
    }

    #[test]
    fn recursive_nominal_queries_distinguish_the_named_alias() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub rec type Row = { Field: Row; };\n")]);
        for name in ["Field", "Row"] {
            let kind = if name == "Field" {
                "a nominal type"
            } else {
                "a type alias"
            };
            let ty = cmd_type_name(&s, name, Palette::plain());
            assert!(ty.contains(kind), "{ty}");
            let purity = cmd_pure_name(&s, name);
            assert!(purity.contains(kind), "{purity}");
        }
    }

    #[test]
    fn cmd_doc_signature_only_without_doc_comment() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn f() -> . { () }\n")]);
        let out = cmd_doc(&s, "f", Palette::plain());
        assert!(out.contains("fn f"));
    }

    #[test]
    fn cmd_doc_resolves_operator_token() {
        // The complete tagged grammar identifies the operator's doc entry.
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;\npub fn add(x: ., y: .) -> . { x }\nop _ + __ { impl add }\n",
        )]);
        let out = cmd_doc(&s, "op _ + __", Palette::plain());
        assert!(out.contains("op _ + __ { impl add"), "got: {out}");
        assert!(!out.contains("unresolved"), "got: {out}");
    }

    #[test]
    fn cmd_doc_on_a_module_renders_summary() {
        // `:doc <module>` renders the module's `///` doc-comment +
        // a one-line item/import count.
        let s = session_with(&[
            (
                "pkg/a",
                "/// Module-level doc for pkg/a.\nmod pkg/a;\n\
             import pkg/other {fn f}\n\
             pub fn run() -> . { () }\n\
             fn helper() -> . { () }\n",
            ),
            ("pkg/other", "mod pkg/other;\npub fn f() -> . { () }\n"),
        ]);
        let out = cmd_doc(&s, "pkg/a", Palette::plain());
        assert!(
            out.contains("Module-level doc for pkg/a."),
            "mod doc-comment should render, got:\n{out}"
        );
        assert!(out.contains("mod pkg/a"), "got:\n{out}");
        assert!(out.contains("2 declared items"), "got:\n{out}");
        assert!(out.contains("1 import"), "got:\n{out}");
    }

    #[test]
    fn cmd_doc_on_a_module_without_doc_comment_still_summarises() {
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        let out = cmd_doc(&s, "pkg/a", Palette::plain());
        assert!(out.contains("mod pkg/a"), "got:\n{out}");
        assert!(out.contains("1 declared item"), "got:\n{out}");
        assert!(out.contains("0 imports"), "got:\n{out}");
    }

    #[test]
    fn cmd_doc_counts_recursive_members_as_declarations() {
        let s = session_with(&[(
            "pkg/a",
            "mod pkg/a;
rec(loop) {
fn first(value: .) -> . { recur second(value) };
fn second(value: .) -> . { recur first(value) }
}
",
        )]);
        let out = cmd_doc(&s, "pkg/a", Palette::plain());
        assert!(out.contains("2 declared items"), "got:\n{out}");
    }

    #[test]
    fn source_reference_block_calls_keep_their_selected_provider() {
        let root = PathBuf::from("/kio-repl-tests/block-references");
        let provider = include_str!("../../tests/fixtures/trailing-blocks/provider.kio");
        let files = [
            (root.join("provider.kio"), provider.to_owned()),
            (
                root.join("other.kio"),
                provider.replace("mod provider;", "mod other;"),
            ),
            (
                root.join("main.kio"),
                concat!(
                    "mod main; import provider {macro packet} import other as second;\n",
                    "fn nested() -> . { packet { packet { () } } }\n",
                    "fn shadow(packet: .) -> . { packet }\n",
                )
                .to_owned(),
            ),
        ]
        .into_iter()
        .collect();
        let mut session = Session::new_in_memory(root, files);
        let loaded = Command::Enter("main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.starts_with("entered main"),
            "{}",
            loaded.output
        );
        let refs = cmd_refs(&session, "packet");
        assert_eq!(refs.lines().count(), 5, "{refs}");
        assert_eq!(refs.matches("in fn nested").count(), 2, "{refs}");
        assert!(
            !refs.contains("other:") && !refs.contains("shadow"),
            "{refs}"
        );
        assert_eq!(cmd_refs(&session, "second.packet").lines().count(), 2);
    }

    #[test]
    fn alias_reference_heads_stay_separate_from_terminal_members() {
        let (_root, session) = session_with_analysis(
            "pkg/api",
            concat!(
                "mod pkg/api;\n",
                "type { Original: .; }\n",
                "type First = Original;\n",
                "type Second = First;\n",
                "fn first_use() { let _ = First.mk(()); () }\n",
                "fn second_use() { let _ = Second.mk(()); () }\n",
                "fn original_use() { let _ = Original.mk(()); () }\n",
            ),
        );
        assert_eq!(
            cmd_refs(&session, "First"),
            concat!(
                "references to `First`:\n",
                "  pkg/api:3:6  in type First\n",
                "  pkg/api:4:15  in type Second\n",
                "  pkg/api:5:26  in fn first_use",
            )
        );
        assert_eq!(
            cmd_refs(&session, "Second"),
            concat!(
                "references to `Second`:\n",
                "  pkg/api:4:6  in type Second\n",
                "  pkg/api:6:27  in fn second_use",
            )
        );
        assert_eq!(
            cmd_refs(&session, "Original"),
            concat!(
                "references to `Original`:\n",
                "  pkg/api:2:8  in type Original\n",
                "  pkg/api:3:14  in type First\n",
                "  pkg/api:5:32  in fn first_use\n",
                "  pkg/api:6:34  in fn second_use\n",
                "  pkg/api:7:29  in fn original_use\n",
                "  pkg/api:7:38  in fn original_use",
            )
        );
    }

    fn reload_fixture() -> (tempfile::TempDir, Session) {
        let root = tempfile::tempdir().unwrap();
        let mut session = Session::new(root.path().canonicalize().unwrap());
        std::fs::write(root.path().join("rates.kio"), RATES).unwrap();
        std::fs::write(root.path().join("billing.kio"), BILLING).unwrap();
        let loaded = cmd_enter(&mut session, "billing", Palette::plain());
        assert!(loaded.starts_with("entered billing"), "{loaded}");
        (root, session)
    }

    const BILLING: &str =
        "mod billing; import rates as r; pure fn invoice() -> r.String { r.currency() }";
    const RATES: &str = r#"mod rates; pub host type String role(str);
pub pure fn currency() -> String { "USD" }
pub pure fn probe() -> . { () }"#;

    fn inspect_billing(session: &mut Session) -> [String; 5] {
        [
            Command::Source("rates.currency".into()),
            Command::Normalize("invoice()".into()),
            Command::Type("r.probe()".into()),
            Command::Pure("r.probe()".into()),
            Command::Refs("rates.currency".into()),
        ]
        .map(|command| {
            command
                .run(
                    session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::plain(),
                )
                .output
        })
    }

    fn failed_billing_reload(explicit: bool) {
        let (root, mut session) = reload_fixture();
        let before = inspect_billing(&mut session);
        assert!(
            before[0].contains("USD") && before[1].contains("USD"),
            "{before:?}"
        );
        assert_eq!(before[3].trim(), "pure");
        std::fs::write(
            root.path().join("rates.kio"),
            RATES.replace("USD", "EUR").replace(
                "pure fn probe() -> . { () }",
                "fn probe() -> String { currency() }",
            ),
        )
        .unwrap();
        std::fs::write(
            root.path().join("billing.kio"),
            BILLING.replace("r.currency()", "missing()"),
        )
        .unwrap();
        if explicit {
            let result = cmd_enter(&mut session, "billing", Palette::plain());
            assert!(
                result.contains("load aborted") && result.contains("missing"),
                "{result}"
            );
        } else {
            assert!(session.refresh().is_err());
        }
        assert_eq!(inspect_billing(&mut session), before);
        std::fs::write(root.path().join("billing.kio"), BILLING).unwrap();
        session.refresh().unwrap();
        let after = inspect_billing(&mut session);
        assert!(
            after[0].contains("EUR") && after[1].contains("EUR"),
            "{after:?}"
        );
        assert_eq!(after[2].trim(), "r.probe() : rates.String");
        assert_eq!(after[3].trim(), "impure");
        assert!(!before[4].contains("in fn probe"));
        assert!(after[4].starts_with(&before[4]) && after[4].ends_with("in fn probe"));
    }

    #[test]
    fn reload_enter_cannot_leave_scratch_using_a_previous_provider() {
        let (root, mut session) = reload_fixture();
        session.leave();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |line: &str| {
            parse_command(line)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("import rates as r;"), "");
        assert_eq!(run("let price = r.currency();"), "");
        assert!(run(":normalize price").contains("USD"));
        // The file can change after the terminal checks for edits but
        // before :enter finishes reading the package.
        std::fs::write(root.path().join("rates.kio"), RATES.replace("USD", "EUR")).unwrap();
        assert!(run(":enter billing").starts_with("entered"));
        let visited = run(":normalize invoice()");
        run(":leave");
        let scratch = run(":normalize price");
        assert_eq!(visited, scratch);
    }

    #[test]
    fn entered_work_is_local_and_rechecks_on_return() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":leave");
        assert_eq!(run("let base = ()"), "");
        let entered = run(":enter billing");
        assert!(entered.contains("import __scratch__ as s;"), "{entered}");
        assert_eq!(run("import __scratch__ as s;"), "");
        assert_eq!(
            run("pure fn helper() -> r.String { let _ = s.base; invoice() }"),
            ""
        );
        assert_eq!(run("let amount = helper()"), "");
        assert!(run(":normalize amount").contains("USD"));
        assert!(run(":source helper").contains("invoice()"));
        assert!(run(":source amount").contains("let amount = helper()"));
        assert!(run(":scope").contains("amount"));
        assert!(run(":undef helper").contains("amount"));
        let conflict = run("fn invoice() { () }");
        assert!(
            conflict.contains("invoice") && conflict.contains("file"),
            "{conflict}"
        );
        assert!(run(":normalize invoice()").contains("USD"));
        run(":leave");
        assert!(!run(":scope").contains("amount"));
        run(":enter rates");
        assert!(!run(":scope").contains("amount"));
        assert_eq!(run("let amount = ()"), "");
        run(":leave");
        std::fs::write(root.path().join("rates.kio"), RATES.replace("USD", "EUR")).unwrap();
        run(":enter billing");
        let shown = run(":normalize amount");
        assert!(shown.contains("EUR"), "{shown}");
        assert!(run(":scope").contains("s (REPL)") || run(":scope").contains("__scratch__"));
        std::fs::write(
            root.path().join("billing.kio"),
            format!("{BILLING}\npure fn helper() -> r.String {{ \"GBP\"[r.String] }}"),
        )
        .unwrap();
        let notice = run(":enter billing");
        assert!(
            notice.contains("removed") && notice.contains("helper"),
            "{notice}"
        );
        assert!(run(":normalize amount").contains("GBP"));
        assert!(!run(":undef helper").contains("removed"));
        run(":enter rates");
        assert_eq!(run(":normalize amount").trim(), "()");
    }

    #[test]
    fn entered_import_aliases_follow_file_scope_rules() {
        let (root, mut session) = reload_fixture();
        std::fs::write(
            root.path().join("billing.kio"),
            format!("{BILLING}\nequiv check {{ (); () }}"),
        )
        .unwrap();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert!(run(":enter billing").contains("entered billing"));
        assert_eq!(run("import __scratch__ as check;"), "");
    }

    #[test]
    fn entered_helpers_respect_the_files_equiv_names() {
        let (_root, mut session) =
            session_with_analysis("main", "mod main; equiv check { (); () }");
        let mut prompt = crate::repl_core::Prompt::default();
        let out = parse_command("fn check() { () }")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .output;
        assert!(out.contains("check") && out.contains("file"), "{out}");
    }

    #[test]
    fn live_spelling_errors_use_the_grammar_even_when_the_input_is_unfinished() {
        let (_root, mut session) =
            session_with_analysis("main", "mod main; fn edges(_x: .) { () }");
        let mut prompt = crate::repl_core::Prompt::default();
        let scope = prompt.preview_scope(&session).unwrap();
        for input in [
            "pkg/path.edge__Xyz",
            "abc_____Xyz",
            "edges(edge__Xyz, \"",
            "edges(edge__Xyz",
            "edges(edge__Xyz, 1",
            "edges(edge__Xyz, 1, 2, 3)",
            "let x = edges(edge__Xyz, 1",
            "fn helper() { edges(edge__Xyz, 1",
            "fn helper() { edges(edge__Xyz, 1) }",
        ] {
            let text =
                scope.check_with_progress(input, Palette::plain(), || panic!("checked {input}"));
            assert!(
                text.as_deref()
                    .is_some_and(|t| t.contains("must separate internal words")),
                "{input}: {text:?}"
            );
        }
        for input in [
            "edges(edge__",
            "edges(T",
            "id[m",
            "edges(_",
            "Element",
            "xyz",
            "edges___",
            "__intrinsics__",
            "pub f",
            "pub pu",
            "host pub",
            "host pub t",
            "edges(\"edge__Xyz",
            "edges( // edge__Xyz",
        ] {
            let text = scope.check(input, Palette::plain());
            assert!(text.is_none(), "{input}: {text:?}");
        }
        let result = parse_command("abc_____Xyz")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .output;
        assert!(result.contains("must separate internal words"), "{result}");
        assert!(!result.contains("did not resolve"), "{result}");
    }

    #[test]
    fn malformed_names_are_not_failed_lookups() {
        let (_root, mut session) =
            session_with_analysis("main", "mod main; fn edges(_x: .) { () }");
        let mut prompt = crate::repl_core::Prompt::default();
        for prefix in [
            "",
            ":doc ",
            ":source ",
            ":which ",
            ":references ",
            ":signature ",
            ":type ",
            ":pure ",
        ] {
            let line = format!("{prefix}edge__Xyz");
            let answer = parse_command(&line)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output;
            assert!(
                answer.contains("must separate internal words"),
                "{line}: {answer}"
            );
            assert!(!answer.contains("did not resolve"), "{line}: {answer}");
        }
    }

    #[test]
    fn distinguish_missing_statement_terminators_from_trailing_prompt_text() {
        let (_root, mut session) = session_with_analysis("main", "mod main; fn edges() { () }");
        let mut prompt = crate::repl_core::Prompt::default();
        let scope = prompt.preview_scope(&session).unwrap();
        for (input, expected) in [
            ("pub zzz", "unexpected token after the expression"),
            ("edges() in", "unexpected token after the expression"),
            (
                ".(x){ let y = x z; y }",
                "expected `;` after the let binding",
            ),
        ] {
            let answer = scope.check(input, Palette::plain()).unwrap();
            assert!(answer.contains(expected), "{input}: {answer}");
            let result = parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output;
            assert!(result.contains(expected), "{input}: {result}");
        }
    }

    #[test]
    fn preview_checks_only_the_submitted_body_and_reuses_its_error() {
        use crate::cmd::check::PROMPT_PACKAGES;
        use crate::pass::typecheck_core::{FOCUSED_BODIES, REUSED_BODIES};
        let (_root, mut session) = session_with_analysis(
            "main",
            "mod main; fn pair(a: ., b: .) { () } fn another() { pair((), ()) }",
        );
        let mut prompt = crate::repl_core::Prompt::default();
        let scope = prompt.preview_scope(&session).unwrap();
        FOCUSED_BODIES.set(0);
        PROMPT_PACKAGES.set(0);
        REUSED_BODIES.set(0);
        assert_eq!(
            scope.check("pair() foo", Palette::plain()).as_deref(),
            Some("error[parse-error]  unexpected token after the expression")
        );
        for input in [
            "pair(",
            ":help",
            "pair",
            "let a = ()",
            "let x =",
            "fn helper()",
            "fn helper(x: .)",
            "let .(a, b) =",
            "pair((), ()) // done\n.>",
        ] {
            assert!(scope.check(input, Palette::plain()).is_none(), "{input}");
        }
        assert_eq!(FOCUSED_BODIES.get(), 0);
        let bad = "pair(())";
        let error = scope.check(bad, Palette::plain()).unwrap();
        assert!(error.starts_with("error[type-error]"), "{error}");
        assert_eq!(FOCUSED_BODIES.get(), 1);
        assert_eq!(PROMPT_PACKAGES.get(), 0);
        let submitted = parse_command(bad)
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .output;
        assert_eq!(submitted.lines().next(), Some(error.as_str()));
        assert_eq!(FOCUSED_BODIES.get(), 1);
        assert_eq!(PROMPT_PACKAGES.get(), 0);
        let valid = "pair((), ())";
        let fresh = prompt.preview_scope(&session).unwrap();
        assert_eq!(
            fresh.check(valid, Palette::plain()).as_deref(),
            Some("type  .")
        );
        assert_eq!(FOCUSED_BODIES.get(), 2);
        let output = parse_command(valid)
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .output;
        assert!(output.contains("pair((), ()) : ."), "{output}");
        assert_eq!(PROMPT_PACKAGES.get(), 1);
        assert_eq!(REUSED_BODIES.get(), 1);
        assert_eq!(FOCUSED_BODIES.get(), 2);
    }

    #[test]
    fn inference_error_shows_the_written_private_signature() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":leave");
        assert_eq!(run("fn need_type[A]() { () }"), "");
        assert_eq!(run("let .(x, y) = ((), ())"), "");
        for call in ["need_type()", ":pure need_type()"] {
            let text = run(call);
            assert!(
                text.contains("cannot infer type argument `A` for `need_type`"),
                "{text}"
            );
            assert!(text.contains("\n  fn need_type[A]()"), "{text}");
            assert!(!text.contains("_scratch"), "{text}");
        }
    }

    #[test]
    fn preview_is_consumed_only_for_the_matching_input_and_checked_tree() {
        use crate::pass::typecheck_core::FOCUSED_BODIES;
        let (root, mut session) =
            session_with_analysis("main", "mod main; fn f(a: ., b: .) { () }");
        let mut prompt = crate::repl_core::Prompt::default();
        let check = |session: &Session, prompt: &crate::repl_core::Prompt, input: &str| {
            prompt
                .preview_scope(session)
                .unwrap()
                .check(input, Palette::plain())
                .unwrap()
        };
        let submit = |session: &mut Session, prompt: &mut crate::repl_core::Prompt, input: &str| {
            parse_command(input)
                .unwrap()
                .run(session, prompt, Palette::plain())
                .output
        };
        // The same generation can see a last-second edit before the worker
        // starts again, including a change from an invalid to a valid call.
        assert!(check(&session, &prompt, "f(())").starts_with("error["));
        assert!(submit(&mut session, &mut prompt, "f((), ())").contains(" : ."));
        assert!(check(&session, &prompt, "f(())").starts_with("error["));
        std::fs::write(
            root.path().join("src/main.kio"),
            "mod main; fn f(a: .) { () }",
        )
        .unwrap();
        session.refresh().unwrap();
        let answer = submit(&mut session, &mut prompt, "f(())");
        assert!(answer.contains(" : ."), "{answer}");

        // The first turn in scratch materializes a module lazily. Its
        // wrapper counter starts over even after queries in a saved module.
        submit(&mut session, &mut prompt, ":leave");
        FOCUSED_BODIES.set(0);
        assert_eq!(check(&session, &prompt, "()"), "type  .");
        assert!(submit(&mut session, &mut prompt, "()").contains(" : ."));
        assert_eq!(
            FOCUSED_BODIES.get(),
            1,
            "the first scratch turn checked its body twice"
        );
    }

    #[test]
    fn previews_use_the_same_prompt_bindings_as_submission() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        for (command, expression) in [
            (":leave", "() // trailing comment"),
            ("let .(a,b) = ((),())", "(a,b)"),
            (":enter main", "((),())"),
            ("import __scratch__ as s;", "s.a"),
            ("let .(a,b) = (s.a, s.b)", "(a,s.b)"),
        ] {
            let answer = parse_command(command)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output;
            assert!(!answer.contains("error"), "{command}: {answer}");
            let scope = prompt.preview_scope(&session).unwrap();
            let feedback = scope
                .check(expression, Palette::plain())
                .unwrap_or_else(|| panic!("{command}: {expression}"));
            let expected = if expression.contains(',') {
                ". & ."
            } else {
                "."
            };
            assert_eq!(feedback, format!("type  {expected}"), "{expression}");
            let submitted = parse_command(expression)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output;
            assert_eq!(
                submitted.lines().next().unwrap(),
                format!("{expression} : {expected}"),
                "{submitted}"
            );
        }
    }

    #[test]
    fn entered_helpers_keep_both_binding_owners() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":leave");
        for line in [
            "import __intrinsics__;",
            "let x = ()",
            "host fn choose() -> . | .;",
            "fn collapse() { __either__[.][.][.](choose(), .(x:.) {x}, .(y:.) {y}) }",
            "let .(a,b) = .() { let x = collapse(); (x,x) }();",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        assert!(run(":enter main").contains("entered main"));
        for line in [
            "import __scratch__ as s;",
            "let x = ((),())",
            "let .(a,b) = .() { let x = s.collapse(); (x,x) }();",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        assert_eq!(
            run(":normalize (s.x,x)").trim(),
            "__pair__((), __pair__((), ()))"
        );
        for expr in [":normalize (s.a,s.b)", ":normalize (a,b)"] {
            let out = run(expr);
            let pair = out
                .trim()
                .strip_prefix("__pair__(")
                .and_then(|v| v.strip_suffix(')'))
                .unwrap_or_else(|| panic!("{out}"));
            let (a, b) = pair.split_once("}, ").unwrap();
            assert_eq!(a, b.strip_suffix('}').unwrap(), "{out}");
        }
    }

    #[test]
    fn entered_helpers_are_available_to_the_prompt_editor() {
        use crate::repl_core::completion::{AstScopeProvider, NameSet, ScopeProvider};
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        for line in [
            "pure fn from_prompt(amount: .) {amount}",
            "let .(first,second) = ((),())",
        ] {
            let result =
                parse_command(line)
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain());
            assert_eq!(result.output, "");
        }
        let names = NameSet::from_session(prompt.scope(&session));
        let provider = AstScopeProvider::new(&names);
        let items = provider.in_scope("", 0);
        for name in ["from_prompt", "invoice", "first", "second"] {
            assert!(
                items.iter().any(|v| v.label == name),
                "{name} missing from {items:?}"
            );
        }
        assert!(!items.iter().any(|item| item.label.starts_with("_group")));
        assert!(
            names.signatures[&("billing".into(), "from_prompt".into())]
                .as_ref()
                .unwrap()
                .label()
                .contains("amount")
        );
    }

    #[test]
    fn entered_type_errors_identify_the_module() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        for line in [
            "host type Cash role(str);",
            r#"pure fn money() -> Cash { "local"[Cash] }"#,
            "let d = money();",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        for line in [
            ":t .[Cash](x: Cash) -> Cash { d }",
            "fn bad[Cash]() -> Cash { d }",
        ] {
            let shown = run(line);
            assert!(
                shown.contains("Cash")
                    && !shown.contains("_visit")
                    && !shown.contains("__scratch__"),
                "{shown}"
            );
        }
    }

    #[test]
    fn entered_alias_rename_keeps_the_previous_provider() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":leave");
        assert_eq!(run("import rates as r;"), "");
        assert_eq!(
            run(r#"pure fn currency() -> r.String { "local"[r.String] }"#),
            ""
        );
        run(":enter billing");
        assert_eq!(run("import __scratch__ as s;"), "");
        assert_eq!(run("pure fn sample() -> r.String { s.currency() }"), "");
        assert!(run(":normalize sample()").contains("local"));
        assert_eq!(run("let sample_value = s.currency()"), "");
        assert_eq!(
            run(r#"pure fn text() -> r.String { "s.currency()"[r.String] }"#),
            ""
        );
        std::fs::write(root.path().join("other.kio"),r#"mod other; import rates as r; pub pure fn currency() -> r.String { "file"[r.String] }"#).unwrap();
        std::fs::write(
            root.path().join("billing.kio"),
            BILLING.replace(
                "import rates as r;",
                "import rates as r; import other as s;",
            ),
        )
        .unwrap();
        let msg = run(":enter billing");
        assert!(msg.contains("renamed") && msg.contains("s_"), "{msg}");
        let result = run(":normalize sample()");
        assert!(result.contains("local"), "{result}");
        assert!(run(":normalize sample_value").contains("local"));
        assert!(run(":source sample_value").contains("s_.currency()"));
        assert!(run(":normalize text()").contains("s.currency()"));
        assert!(run(":normalize s.currency()").contains("file"));
    }

    #[test]
    fn entered_retraction_survives_the_loss_of_an_operator() {
        let (root, mut session) = session_with_analysis(
            "main",
            "mod main; pure fn left(x:., _y:.) {x} op _ + _ { impl left };",
        );
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        for line in [
            "fn helper() { () + () }",
            "fn caller() { helper() }",
            "let independent = ()",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        std::fs::write(
            root.path().join("src/main.kio"),
            "mod main; pure fn left(x:., _y:.) {x} op _ * _ { impl left };",
        )
        .unwrap();
        let msg = run(":enter main");
        assert!(msg.contains("helper") && msg.contains("caller"), "{msg}");
        assert_eq!(run(":norm independent").trim(), "()");
        assert!(run(":source helper").contains("() + ()"));
        assert_eq!(run("fn fresh() { () * () }"), "");
        let removed = run(":undef -r helper");
        assert!(
            removed.contains("helper") && removed.contains("caller"),
            "{removed}"
        );
    }

    #[test]
    fn entered_and_scratch_nominals_keep_their_internal_references() {
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        for switch in [":leave", ":enter billing"] {
            run(switch);
            assert_eq!(run("rec type { List: . | List; };"), "");
            assert_eq!(run("type { First: .; Second: First; };"), "");
            assert_eq!(run("fn keep(x: List) -> List {x}"), "");
            assert!(run(":undef List").contains("keep"));
        }
    }

    #[test]
    fn entered_missing_prompt_import_does_not_hide_independent_users() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let file = root.path().join("aux.kio");
        let source = "mod aux; pub fn run() { () }";
        std::fs::write(&file, source).unwrap();
        run(":enter billing");
        for line in [
            "import aux as a;",
            "fn dependent() { a.run() }",
            "let independent = ()",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        std::fs::remove_file(&file).unwrap();
        let shown = run(":enter billing");
        assert!(
            shown.contains("aux") && shown.contains("dependent"),
            "{shown}"
        );
        assert_eq!(run(":norm independent").trim(), "()");
        assert!(run(":source dependent").contains("a.run()"));
        assert_eq!(run("let another = ()"), "");
        std::fs::write(&file, source).unwrap();
        run(":enter billing");
        assert_eq!(run(":norm dependent()").trim(), "()");
    }

    #[test]
    fn entered_local_selector_uses_the_displayed_module_name() {
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("fn from_prompt(x: .) { x }"), "");
        assert_eq!(run("fn dependant() -> r.String { invoice() }"), "");
        let hits = run(":refs invoice");
        assert!(hits.contains("in fn dependant"), "{hits}");
        for command in [":source", ":sig", ":t", ":pure", ":which", ":doc", ":refs"] {
            let bare = run(&format!("{command} from_prompt"));
            let qualified = run(&format!("{command} billing.from_prompt"));
            assert_eq!(bare, qualified, "{command}");
        }
    }

    #[test]
    fn entered_rename_cannot_reuse_a_removed_import_still_in_a_helper() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let file = root.path().join("billing.kio");
        std::fs::write(&file, "mod billing; import rates as s_;").unwrap();
        run(":enter billing");
        assert_eq!(run("import __scratch__ as s;"), "");
        assert_eq!(run("fn helper() { s_.probe() }"), "");
        std::fs::write(&file, "mod billing; import rates as s;").unwrap();
        let msg = run(":enter billing");
        assert!(msg.contains("s__") && msg.contains("helper"), "{msg}");
    }

    #[test]
    fn entered_missing_import_keeps_its_local_name_reserved() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        std::fs::write(
            root.path().join("other.kio"),
            "mod other; pub fn pick() { () }",
        )
        .unwrap();
        let file = root.path().join("provider.kio");
        std::fs::write(&file, "mod provider; pub fn pick() { () }").unwrap();
        run(":enter billing");
        assert_eq!(run("import provider {fn pick}"), "");
        assert_eq!(run("fn helper() { pick() }"), "");
        std::fs::write(&file, "mod provider;").unwrap();
        assert!(run(":enter billing").contains("helper"));
        let err = run("import other {fn pick}");
        assert!(err.contains("pick") && err.contains("error"), "{err}");
        assert!(run(":scope").contains("unavailable"));
    }

    #[test]
    fn entered_rename_updates_the_positions_of_later_binding_names() {
        let (root, mut session) = reload_fixture();
        std::fs::write(root.path().join("billing.kio"), "mod billing;").unwrap();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":enter billing");
        assert_eq!(run("import rates as r;"), "");
        assert_eq!(
            run("let .(a: r.String, b: r.String) = (r.currency(), r.currency())"),
            ""
        );
        std::fs::write(
            root.path().join("billing.kio"),
            "mod billing; fn r() { () }",
        )
        .unwrap();
        let msg = run(":enter billing");
        assert!(msg.contains("r_"), "{msg}");
        let local = prompt.scope(&session).helpers().unwrap();
        let inputs = local.inputs.as_ref().unwrap();
        let owner = local.current().unwrap();
        let found = resolve_declaration(local, "b").unwrap();
        let offset = inputs
            .original(found.name_span(local).unwrap().start)
            .unwrap() as usize;
        assert_eq!(owner.rsplit_once('/').unwrap().0, "billing");
        assert!(
            inputs.text[offset..].starts_with("b:"),
            "{offset} {}",
            inputs.text
        );
    }

    #[test]
    fn entered_selectors_preserve_syntax_and_provider_identity() {
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":leave");
        assert_eq!(run("let x = ()"), "");
        run(":enter billing");
        assert_eq!(run("import __scratch__ as s;"), "");
        assert_eq!(run("let x = ((),())"), "");
        assert!(!run(":source billing.(x)").contains("let x"));
        assert_eq!(run(":which billing.x"), "billing.x");
        let all = run(":which x");
        assert!(
            all.contains("billing.x")
                && all.contains("__scratch__.x")
                && !all.contains("_scratch0"),
            "{all}"
        );
        assert_eq!(run(":which s.x"), "__scratch__.x");
    }

    #[test]
    fn entered_hint_avoids_unavailable_imports() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let file = root.path().join("aux.kio");
        std::fs::write(&file, "mod aux;").unwrap();
        run(":enter billing");
        assert_eq!(run("import aux as s;"), "");
        run(":leave");
        assert_eq!(run("let x = ()"), "");
        std::fs::remove_file(&file).unwrap();
        let shown = run(":enter billing");
        assert!(shown.contains("import __scratch__ as s_;"), "{shown}");
        assert_eq!(run("import __scratch__ as s_;"), "");
        assert_eq!(run(":norm s_.x").trim(), "()");
    }

    #[test]
    fn entered_import_does_not_become_scratch_after_deletion() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let file = root.path().join("_scratch0.kio");
        std::fs::write(&file, "mod _scratch0; pub fn saved() {()}").unwrap();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":enter billing");
        for input in [
            "import _scratch0 as a;",
            "import __scratch__ as s;",
            "let ok = ()",
            "fn helper(){a.saved()}",
        ] {
            assert_eq!(run(input), "", "{input}");
        }
        std::fs::remove_file(file).unwrap();
        let out = run(":enter billing");
        assert!(out.contains("helper"), "{out}");
        assert_eq!(run(":norm ok").trim(), "()");
        assert!(!run(":norm helper()").trim().eq("()"));
    }

    #[test]
    fn entered_operator_cannot_change_provider_while_suspended() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        std::fs::write(
            root.path().join("a.kio"),
            "mod a; pub fn left(x:., _y:.) {x} pub op _ + _ {impl left};",
        )
        .unwrap();
        std::fs::write(
            root.path().join("b.kio"),
            "mod b; pub fn right(_x:., y:.) {y} pub op _ ++ _ {impl right};",
        )
        .unwrap();
        run(":enter billing");
        for input in [
            "import a {op _ + _ as _ ++ _}",
            "fn helper() { () ++ () }",
            "let ok = ()",
        ] {
            assert_eq!(run(input), "", "{input}");
        }
        std::fs::write(
            root.path().join("billing.kio"),
            "mod billing; import b {op _ ++ _}",
        )
        .unwrap();
        let out = run(":enter billing");
        assert!(out.contains("helper"), "{out}");
        assert_ne!(run(":norm helper()").trim(), "()");
        assert_eq!(run(":norm ok").trim(), "()");
        assert_eq!(run(":norm () ++ ()").trim(), "()");
        assert_eq!(run("fn fresh() { () ++ () }"), "");
        assert_eq!(run(":norm fresh()").trim(), "()");
        std::fs::write(root.path().join("billing.kio"), BILLING).unwrap();
        let changed = run(":enter billing");
        assert_eq!(run(":norm helper()").trim(), "()");
        assert!(
            changed.contains("fresh") && run(":norm fresh()").trim() != "()",
            "{changed}"
        );
    }

    #[test]
    fn entered_operator_reservation_uses_its_local_grammar() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let a = root.path().join("a.kio");
        std::fs::write(
            &a,
            "mod a; pub fn left(x:., _y:.) {x} pub op _ + _ {impl left};",
        )
        .unwrap();
        std::fs::write(root.path().join("b.kio"),"mod b; pub fn left(x:., _y:.) {x} pub op _ ++ _ {impl left}; pub op _ + _ {impl left};").unwrap();
        run(":enter billing");
        assert_eq!(run("import a {op _ + _ as _ ++ _}"), "");
        assert_eq!(run("fn helper() { () ++ () }"), "");
        std::fs::write(&a, "mod a;").unwrap();
        let shown = run(":enter billing");
        assert!(shown.contains("helper"), "{shown}");
        let taken = run("import b {op _ ++ _}");
        assert!(
            taken.contains("reserved") && taken.contains("++"),
            "{taken}"
        );
        assert_eq!(run("import b {op _ + _}"), "");
    }

    #[test]
    fn entered_alias_follows_its_selective_import_after_reload() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("import rates {fn currency as get}"), "");
        assert_eq!(run("fn helper() -> r.String { get() }"), "");
        assert_eq!(run("fn other(get:.) { get }"), "");
        std::fs::write(
            root.path().join("rates.kio"),
            RATES.replace("currency()", "renamed()"),
        )
        .unwrap();
        std::fs::write(
            root.path().join("billing.kio"),
            "mod billing; import rates as r;",
        )
        .unwrap();
        let lost = run(":enter billing");
        assert!(lost.contains("helper"), "{lost}");
        std::fs::write(root.path().join("rates.kio"), RATES).unwrap();
        std::fs::write(
            root.path().join("billing.kio"),
            format!(r#"{BILLING} fn get() -> r.String {{ "file"[r.String] }}"#),
        )
        .unwrap();
        let msg = run(":enter billing");
        let result = run(":norm helper()");
        assert!(
            result.contains("USD") && msg.contains("get_"),
            "{msg}\n{result}"
        );
        assert!(run(":source helper").contains("get_()"));
        assert!(!run(":source other").contains("get_"));
    }

    #[test]
    fn entered_suspended_operator_preserves_two_import_renames() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let file = root.path().join("billing.kio");
        let binary = "mod billing; fn left(x:., _y:.) {x} op _ ? _ { impl left };";
        std::fs::write(root.path().join("a.kio"), "mod a; pub fn pick() {()}").unwrap();
        std::fs::write(&file, binary).unwrap();
        run(":enter billing");
        assert_eq!(run("import a {fn pick as get}"), "");
        assert_eq!(run("fn helper() { get() ? () }"), "");
        std::fs::write(&file,"mod billing; fn get(){()} fn choose(x:., _y:., _z:.) { x } op _ ? _ : __ { impl choose };").unwrap();
        let out = run(":enter billing");
        assert!(out.contains("helper") && out.contains("get_"), "{out}");
        std::fs::write(&file, format!("{binary} fn get(){{()}} fn get_(){{()}}")).unwrap();
        let notice = run(":enter billing");
        let body = run(":source helper");
        assert!(body.contains("get__()"), "{notice} / {body}");
    }

    #[test]
    fn entered_operator_arity_change_keeps_other_inputs() {
        let (root, mut session) = session_with_analysis(
            "main",
            "mod main; fn left(x:., _y:.) { x } op _ ? _ { impl left };",
        );
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        std::fs::write(
            root.path().join("src/aux.kio"),
            "mod aux; pub fn unit() { () }",
        )
        .unwrap();
        run(":enter main");
        assert_eq!(run("import aux as s;"), "");
        assert_eq!(run("fn support() { s.unit() }"), "");
        assert_eq!(run("fn helper() { support() ? () }"), "");
        assert_eq!(run("let ok = ()"), "");
        std::fs::write(
            root.path().join("src/main.kio"),
            "mod main; fn choose(x:., _y:., _z:.) { x } op _ ? _ : __ { impl choose };",
        )
        .unwrap();
        let msg = run(":enter main");
        assert!(msg.contains("helper"), "{msg}");
        assert_eq!(run(":norm ok").trim(), "()");
        assert_eq!(run("fn now() { () ? () : () }"), "");
        std::fs::write(
            root.path().join("src/main.kio"),
            "mod main; fn s(){()} fn choose(x:., _y:., _z:.) { x } op _ ? _ : __ { impl choose };",
        )
        .unwrap();
        let moved = run(":enter main");
        assert!(moved.contains("s_"), "{moved}");
        assert_eq!(run(":norm ok").trim(), "()");
        assert!(run(":source support").contains("s_.unit"));
        let blocked = run(":undef support");
        assert!(
            blocked.contains("helper") && !blocked.contains("removed"),
            "{blocked}"
        );
        assert!(run(":undef helper").contains("removed"));
        assert_eq!(run(":norm now()").trim(), "()");
    }

    #[test]
    fn entered_references_never_treat_prompt_imports_as_file_text() {
        let (root, mut session) = reload_fixture();
        std::fs::write(root.path().join("billing.kio"), "mod billing; // 1234λ").unwrap();
        std::fs::write(
            root.path().join("a.kio"),
            "mod a; pub fn first(x:., _y:.) {x} pub op _ + _ {impl first};",
        )
        .unwrap();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        run(":enter billing");
        assert_eq!(run("import a {op _ + _}"), "");
        let out = run(":refs op _ + _");
        assert!(!out.contains("billing:") && out.contains("a:1:"), "{out}");
    }

    #[test]
    fn entered_view_shares_the_saved_analysis_until_scratch_is_imported() {
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let output = parse_command("pure fn helper() -> r.String { invoice() }")
            .unwrap()
            .run(&mut session, &mut prompt, Palette::plain())
            .output;
        assert_eq!(output, "");
        assert!(std::ptr::eq(
            prompt.scope(&session).analysis().unwrap(),
            session.analysis().unwrap()
        ));
    }

    #[test]
    fn entered_view_reuses_only_an_unchanged_visit() {
        let (_root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let inputs = |saved: &Session, prompt: &crate::repl_core::Prompt| {
            prompt
                .scope(saved)
                .inspection_scope()
                .unwrap()
                .inputs
                .clone()
                .expect("checked helper inputs")
        };
        let mut submit = |text: &str| {
            parse_command(text)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        submit(":leave");
        assert_eq!(submit("let x = ()"), "");
        submit(":enter billing");
        assert_eq!(submit("import __scratch__ as s;"), "");
        assert_eq!(submit("let copy = s.x"), "");
        let initial = inputs(&session, &prompt);
        let mut submit = |text: &str| {
            parse_command(text)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        submit(":leave");
        assert!(!submit(":scope").contains("copy"));
        submit(":enter billing");
        assert!(std::sync::Arc::ptr_eq(&initial, &inputs(&session, &prompt)));
    }

    #[test]
    fn entered_view_tracks_saved_files_and_revised_scratch() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut submit = |text: &str| {
            parse_command(text)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        submit(":leave");
        assert_eq!(submit("pure fn sample() { () }"), "");
        submit(":enter billing");
        assert_eq!(submit("import __scratch__ as s;"), "");
        assert_eq!(submit("pure fn helper() -> r.String { invoice() }"), "");
        assert_eq!(submit("pure fn copy() { s.sample() }"), "");
        // The file never entered scratch's import closure.
        let hits = submit(":refs rates.currency");
        assert!(hits.contains("in fn invoice"), "{hits}");
        assert_eq!(submit(":normalize copy()").trim(), "()");
        submit(":leave");
        assert_eq!(submit("pure fn sample() -> . & . { ((), ()) }"), "");
        let notice = submit(":enter billing");
        assert!(notice.contains("copy"), "{notice}");
        assert_eq!(submit("pure fn copy() -> . & . { s.sample() }"), "");
        assert_eq!(submit(":normalize copy()").trim(), "__pair__((), ())");
        submit(":leave");
        std::fs::write(root.path().join("rates.kio"), RATES.replace("USD", "EUR")).unwrap();
        submit(":enter billing");
        assert!(submit(":normalize helper()").contains("EUR"));
    }

    #[test]
    fn entered_view_never_counts_a_generated_file_as_a_saved_input() {
        let root = tempfile::tempdir().unwrap();
        let mut session = Session::new(root.path().canonicalize().unwrap());
        let mut prompt = crate::repl_core::Prompt::default();
        let mut submit = |text: &str| {
            parse_command(text)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        std::fs::write(root.path().join("a.kio"), "mod a;").unwrap();
        let b = root.path().join("b.kio");
        std::fs::write(&b, "mod b; pub fn old() { () }").unwrap();
        assert!(submit(":enter a").contains("entered a"));
        assert_eq!(submit("import __scratch__ as s;"), "");
        assert!(submit(":ls b").contains("old"));
        submit(":leave");
        std::fs::remove_file(&b).unwrap();
        std::fs::write(root.path().join("_scratch0.kio"), "mod _scratch0;\n").unwrap();
        assert!(submit(":enter a").contains("entered a"));
        let listing = submit(":ls b");
        assert!(!listing.contains("old"), "{listing}");
    }

    #[test]
    fn entered_helpers_use_private_operators() {
        let (_root, mut session) = session_with_analysis(
            "main",
            "mod main;
            pure fn left(x:., _y:.) { x }
            op _ + _ { impl left };
        ",
        );
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("fn helper() { () + () }"), "");
        let removed = run(":undef helper");
        assert!(removed.contains("removed helper"), "{removed}");
    }

    #[test]
    fn entered_helpers_show_the_written_module_and_declaration() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("let .(f, g) = (.() { () }, .() { () });"), "");
        let shown = run(":normalize f");
        assert!(
            shown.contains("main.f, g::<fn@") && !shown.contains("_visit"),
            "{shown}"
        );
        assert_eq!(run("type { Price: .; };"), "");
        let price = run(":t Price.mk(())");
        assert!(
            !price.contains("_visit") && price.contains("Price"),
            "{price}"
        );
    }

    #[test]
    fn entered_helpers_cannot_access_a_siblings_subtree() {
        let (root, mut session) = reload_fixture();
        let sub = root.path().join("billing/_visit0");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            sub.join("detail.kio"),
            "mod billing/_visit0/detail; pub(billing/_visit0) fn secret() { () }",
        )
        .unwrap();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        let reloaded = run(":enter billing");
        assert!(reloaded.contains("entered billing"), "{reloaded}");
        assert_eq!(run("import billing/_visit0/detail as d;"), "");
        let hidden = run("fn helper() { d.secret() }");
        assert!(hidden.contains("secret"), "{hidden}");
    }

    #[test]
    fn entered_helpers_accept_local_operators_in_bare_expressions() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        assert_eq!(run("pure fn left(x:., _y:.) {x}"), "");
        assert_eq!(run("op _ + _ { impl left };"), "");
        let shown = run("() + ()");
        assert!(!shown.contains("error") && shown.contains("()"), "{shown}");
    }

    #[test]
    fn entered_definitions_survive_independent_repairs() {
        let (root, mut session) = reload_fixture();
        let mut prompt = crate::repl_core::Prompt::default();
        let mut run = |input: &str| {
            parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::plain())
                .output
        };
        for line in [
            "let price = invoice()",
            "let copy = price",
            "let separate = ()",
        ] {
            assert_eq!(run(line), "", "{line}");
        }
        std::fs::write(
            root.path().join("billing.kio"),
            "mod billing; fn new_code() { () }",
        )
        .unwrap();
        let notices = run(":enter billing");
        assert!(
            notices.contains("price") && notices.contains(":source"),
            "{notices}"
        );
        assert!(run(":source price").contains("invoice()"));
        assert_eq!(run(":normalize separate").trim(), "()");
        assert_eq!(run(":normalize new_code()").trim(), "()");
        assert!(run(":scope").contains("copy"));
        assert_eq!(run("let price = ()"), "");
        assert_eq!(run(":normalize copy").trim(), "()");
    }

    #[test]
    fn reload_missing_import_cannot_rebind_a_suspended_caller() {
        let (root, mut session) = reload_fixture();
        session.leave();
        let mut prompt = crate::repl_core::Prompt::default();
        prompt.define(&session, "import rates as r;").unwrap();
        prompt
            .define(&session, "let price = r.currency();")
            .unwrap();
        std::fs::remove_file(root.path().join("billing.kio")).unwrap();
        std::fs::remove_file(root.path().join("rates.kio")).unwrap();
        std::fs::write(
            root.path().join("other.kio"),
            RATES.replace("rates;", "other;").replace("USD", "EUR"),
        )
        .unwrap();
        session.refresh().unwrap();
        assert!(!prompt.recheck(&session).is_empty());
        assert!(prompt.define(&session, "import other as r;").is_err());
        assert!(prompt.define(&session, "import other as another;").is_ok());
        assert!(prompt.repair_advice().contains("price"));
        std::fs::write(root.path().join("rates.kio"), RATES).unwrap();
        session.refresh().unwrap();
        assert!(prompt.recheck(&session).is_empty());
        assert!(
            cmd_normalize(prompt.scope_mut(&mut session), "price", Palette::plain())
                .contains("USD")
        );
    }

    #[test]
    fn reload_explicit_queries_keep_the_checked_provider() {
        failed_billing_reload(true);
    }

    #[test]
    fn reload_watched_queries_keep_the_checked_provider() {
        failed_billing_reload(false);
    }

    #[test]
    fn reload_does_not_discover_unchecked_files_during_queries() {
        let (root, mut session) = reload_fixture();
        let before = inspect_billing(&mut session);
        std::fs::write(root.path().join("broken.kio"), "mod broken; fn incomplete(").unwrap();
        assert!(session.refresh().is_err());
        assert_eq!(inspect_billing(&mut session), before);
    }

    #[cfg(unix)]
    #[test]
    fn entering_rechecks_output_aliases_even_with_unchanged_sources() {
        let (root, mut session) = reload_fixture();
        std::fs::create_dir(root.path().join("src")).unwrap();
        for name in ["rates.kio", "billing.kio"] {
            std::fs::rename(root.path().join(name), root.path().join("src").join(name)).unwrap();
        }
        std::fs::write(
            root.path().join("billing.pkg.kio"),
            r#"pkg billing; build { target js { out "out/js"; }; target ts { out "out/ts"; } }"#,
        )
        .unwrap();
        session.refresh().unwrap();
        assert!(session.detect_source_changes().is_empty());
        std::fs::create_dir_all(root.path().join("out/js")).unwrap();
        std::os::unix::fs::symlink("js", root.path().join("out/ts")).unwrap();
        assert!(session.refreshed().is_err());
        let message = cmd_enter(&mut session, "rates", Palette::plain());
        assert!(message.contains("load aborted"), "{message}");
        assert_eq!(session.current(), Some("billing"));
        std::fs::remove_file(root.path().join("out/ts")).unwrap();
        cmd_enter(&mut session, "rates", Palette::plain());
        assert_eq!(session.current(), Some("rates"));
    }

    #[test]
    fn entering_a_module_follows_the_checked_inventory() {
        let (root, mut session) = reload_fixture();
        assert!(session.detect_source_changes().is_empty());
        let before = inspect_billing(&mut session);
        let enter = |s: &mut Session| cmd_enter(s, "new_module", Palette::plain());
        assert!(enter(&mut session).contains("no regular module"));
        assert_eq!(inspect_billing(&mut session), before);

        let path = root.path().join("new_module.kio");
        std::fs::write(&path, "mod new_module; fn bad(").unwrap();
        assert!(enter(&mut session).contains("load aborted"));
        assert_eq!(inspect_billing(&mut session), before);
        std::fs::write(&path, "mod new_module;").unwrap();
        assert!(enter(&mut session).starts_with("entered new_module"));
        assert_eq!(session.current(), Some("new_module"));
        assert!(session.detect_source_changes().is_empty());
        std::fs::remove_file(&path).unwrap();
        assert!(enter(&mut session).contains("no regular module"));
        assert_eq!(session.current(), Some("new_module"));
    }

    #[test]
    fn reload_missing_target_does_not_publish_a_valid_update() {
        let (root, mut session) = reload_fixture();
        let before = inspect_billing(&mut session);
        std::fs::write(root.path().join("rates.kio"), RATES.replace("USD", "EUR")).unwrap();
        let result = cmd_enter(&mut session, "absent", Palette::plain());
        assert!(result.contains("no regular module"), "{result}");
        assert_eq!(inspect_billing(&mut session), before);
    }

    #[test]
    fn reload_refreshes_the_closure_of_each_explicit_module() {
        let (root, mut session) = reload_fixture();
        std::fs::write(
            root.path().join("eu.kio"),
            RATES.replace("mod rates", "mod eu"),
        )
        .unwrap();
        std::fs::write(
            root.path().join("billing.kio"),
            BILLING.replace("rates", "eu"),
        )
        .unwrap();
        session.refresh().unwrap();
        assert_eq!(session.current(), Some("billing"));
        assert!(session.module("eu").is_some());
        assert!(session.module("rates").is_none());
    }

    #[test]
    fn source_reference_ownership_tracks_successful_snapshots() {
        let root = tempfile::tempdir().unwrap();
        let files = [
            (
                "demo/a.kio",
                include_str!(
                    "../../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/a.kio"
                ),
            ),
            (
                "demo/b.kio",
                include_str!(
                    "../../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/b.kio"
                ),
            ),
            (
                "demo/main.kio",
                include_str!(
                    "../../../test-data/goldens/00_success/repl_reference_ownership/workdir/demo/main.kio"
                ),
            ),
        ];
        std::fs::create_dir(root.path().join("demo")).unwrap();
        for (path, source) in files {
            std::fs::write(root.path().join(path), source).unwrap();
        }
        let mut session = Session::new(root.path().to_owned());
        let loaded = Command::Enter("demo/main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.starts_with("entered demo/main"),
            "{}",
            loaded.output
        );
        let original = cmd_refs(&session, "truth");
        assert!(
            original.contains("demo/a:") && original.contains("in fn literal_use"),
            "{original}"
        );
        assert!(
            !original.contains("shadow") && !original.contains("demo/b:"),
            "{original}"
        );
        let main = root.path().join("demo/main.kio");
        let edited = files[2].1.replace("import demo/a {", "import demo/b {");
        std::fs::write(&main, &edited).unwrap();
        session.refresh().unwrap();
        for query in ["truth", "build", "Field"] {
            let refs = cmd_refs(&session, query);
            assert!(refs.contains("demo/b:"), "{query}: {refs}");
            assert!(!refs.contains("demo/a:"), "{query}: {refs}");
        }
        let retained = cmd_refs(&session, "truth");
        std::fs::write(&main, "mod demo/main; fn incomplete(").unwrap();
        assert!(session.refresh().is_err());
        assert_eq!(cmd_refs(&session, "truth"), retained);
        std::fs::write(&main, files[2].1).unwrap();
        session.refresh().unwrap();
        assert_eq!(cmd_refs(&session, "truth"), original);
    }

    #[test]
    fn declaration_refs_follow_all_selective_aliases_but_not_other_providers() {
        let root = PathBuf::from("/kio-repl-tests/selective-aliases");
        let files = [
            (root.join("provider.kio"), "mod provider; pub fn foo() { () }".to_owned()),
            (root.join("other.kio"), "mod other; pub fn foo() { () }".to_owned()),
            (root.join("main.kio"), "mod main; import provider {fn foo as first; fn foo as foo} import other {fn foo as unrelated} fn run() { first(); foo() } fn other_use() { unrelated() }".to_owned()),
        ].into_iter().collect();
        let mut session = Session::new_in_memory(root, files);
        let loaded = Command::Enter("main".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(
            loaded.output.starts_with("entered main"),
            "{}",
            loaded.output
        );
        for query in ["first", "foo", "provider.foo"] {
            let refs = cmd_refs(&session, query);
            assert_eq!(refs.matches("in fn run").count(), 2, "{query}: {refs}");
            assert!(refs.contains("provider:"), "{query}: {refs}");
            assert!(
                !refs.contains("other_use") && !refs.contains("other:"),
                "{query}: {refs}"
            );
        }
    }

    #[test]
    fn cmd_refs_finds_call_site() {
        let (_root, s) = session_with_analysis(
            "pkg/a",
            "mod pkg/a;
pub fn helper() -> . { () }
pub fn run() -> . { helper() }
",
        );
        let out = cmd_refs(&s, "helper");
        assert_eq!(out.matches("pkg/a:").count(), 2, "got: {out}");
    }

    #[test]
    fn cmd_refs_includes_ordinary_nominal_rhs_references() {
        let (_root, s) = session_with_analysis(
            "pkg/a",
            "mod pkg/a;\ntype { Field: .; };\ntype Row = Field;\n",
        );
        let out = cmd_refs(&s, "Field");
        assert_eq!(out.matches("pkg/a:").count(), 2, "got: {out}");
    }

    #[test]
    fn enclosing_item_label_picks_each_item_kind() {
        // Drive each `Item` variant through `enclosing_item_label` —
        // offset inside the item's span returns the matching label,
        // offset outside falls back to the module label.
        let m = crate::pass::parser::parse(
            "mod pkg/a;
pub fn run() -> . { () }
type Foo = .;
type { Box[A]: A { mk; get; }; };
type Color = { Red: .; Green: .; };
equiv e { (); () }
op _ + __ { impl run; };
",
        )
        .expect("parses");
        let pick = |needle: &str| {
            // Pick an offset inside the named item's declaration.
            let src = "mod pkg/a;
pub fn run() -> . { () }
type Foo = .;
type { Box[A]: A { mk; get; }; };
type Color = { Red: .; Green: .; };
equiv e { (); () }
op _ + __ { impl run; };
";
            src.find(needle).expect("needle present") as u32
        };
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("fn run")),
            "in fn run"
        );
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("type Foo")),
            "in type Foo"
        );
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("Box[A]")),
            "in type Box"
        );
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("type Color")),
            "in type Color"
        );
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("equiv e")),
            "in equiv e"
        );
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", pick("op _")),
            "in op _ + __"
        );
        // Offset at byte 0 — before any item, inside the `mod` header.
        assert_eq!(
            enclosing_item_label(&m, "pkg/a", 0),
            "in module pkg/a",
            "an offset outside every item falls back to the module label"
        );
    }

    #[test]
    fn enclosing_item_label_picks_recursive_member() {
        let source = "mod pkg/a;
rec(loop) {
fn first(value: .) -> . { recur second(value) };
fn second(value: .) -> . { recur first(value) }
}
";
        let module = crate::pass::parser::parse(source).expect("parses");
        let first_call = source.find("recur second").expect("first body") as u32;
        let second_call = source.find("recur first").expect("second body") as u32;
        assert_eq!(
            enclosing_item_label(&module, "pkg/a", first_call),
            "in fn first"
        );
        assert_eq!(
            enclosing_item_label(&module, "pkg/a", second_call),
            "in fn second"
        );
    }

    #[test]
    fn unresolved_name_reports_no_current_module() {
        let s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        let out = cmd_type_name(&s, "x", Palette::plain());
        assert!(out.contains("no current module"), "got: {out}");
    }

    #[test]
    fn fqn_resolution_across_loaded_modules() {
        let s = session_with(&[
            ("pkg/a", "mod pkg/a;\npub fn fa() -> . { () }\n"),
            ("pkg/b", "mod pkg/b;\npub fn fb() -> . { () }\n"),
        ]);
        // Current is pkg/b; resolve pkg/a.fa by FQN.
        let out = cmd_source(&s, "pkg/a.fa", Palette::plain());
        assert!(out.contains("fn fa"), "got: {out}");
    }

    fn single_component_fqn_session() -> Session {
        let root = PathBuf::from("/kio-repl-tests/root-fqn");
        let files = [
            (
                "list.kio",
                "mod list;\n/// Root item.\npub pure fn item(value: .) -> . { value }\n",
            ),
            (
                "other.kio",
                "mod other;\npub fn item(left: ., right: .) -> . { left }\npub fn alias_only() -> . { () }\n",
            ),
            (
                "app.kio",
                "mod app;\nimport list as declared;\nimport other as list;\nfn item() -> . { () }\nfn use_root() -> . { declared.item(()) }\n",
            ),
        ]
        .into_iter()
        .map(|(path, source)| (root.join(path), source.to_owned()))
        .collect();
        let mut session = Session::new_in_memory(root, files);
        let loaded = Command::Enter("app".to_owned()).run(
            &mut session,
            &mut crate::repl_core::Prompt::default(),
            Palette::plain(),
        );
        assert!(loaded.output.contains("entered app"), "{}", loaded.output);
        session
    }

    #[test]
    fn command_completion_respects_exact_module_precedence_and_expression_fallback() {
        use crate::repl_core::completion::{AstScopeProvider, CandidateKind, NameSet, complete};
        let session = single_component_fqn_session();
        let names = NameSet::from_session(&session);
        let scope = AstScopeProvider::new(&names);
        for view in [
            "doc",
            "source",
            "signature",
            "which",
            "refs",
            "type",
            "pure",
        ] {
            let input = format!(":{view} list.");
            let options = complete(&names, &scope, &input, input.len()).candidates;
            let mut exact = options.iter().filter(|c| c.label == "list.item");
            let card = exact.next().unwrap();
            assert!(exact.next().is_none(), "{input}: {options:?}");
            assert!(
                card.description.as_deref().unwrap().contains("value: ."),
                "{input}: {card:?}"
            );
            assert_eq!(
                options.iter().any(|c| c.label == "list.alias_only"),
                matches!(view, "type" | "pure"),
                "{input}: {options:?}"
            );
        }
        let session = session_with(&[
            ("read", "mod read; pub fn item() { () }"),
            (
                "main",
                "mod main; import read as api; fn read(page: .) { page }",
            ),
        ]);
        let names = NameSet::from_session(&session);
        let scope = AstScopeProvider::new(&names);
        let options = complete(&names, &scope, ":doc rea", 8);
        let card = options
            .candidates
            .iter()
            .find(|c| c.label == "read")
            .unwrap();
        assert_eq!(card.kind, CandidateKind::Module);
        assert!(cmd_doc(&session, "read", Palette::plain()).starts_with("mod read"));
        assert!(cmd_signature(&session, "read", Palette::plain()).contains("page: ."));
    }

    #[test]
    fn single_component_fqn_completion_executes_named_views() {
        use crate::repl_core::completion::{AstScopeProvider, NameSet, complete};

        let mut session = single_component_fqn_session();
        let names = NameSet::from_session(&session);
        let scope = AstScopeProvider::new(&names);
        for (view, expected) in [
            ("signature", "pub pure fn item(value: .)"),
            (
                "source",
                "/// Root item.\npub pure fn item(value: .) { value }",
            ),
            ("doc", "Root item.\n\npub pure fn item(value: .)"),
            ("which", "list.item"),
            ("type", "list.item : . -> ."),
            ("pure", "pure"),
        ] {
            let mut line = format!(":{view} list.it");
            let completion = complete(&names, &scope, &line, line.len());
            let candidate = completion
                .candidates
                .iter()
                .find(|candidate| candidate.label == "list.item")
                .expect("loaded root-module FQN is offered");
            line.replace_range(completion.replace, &candidate.label);
            assert_eq!(line, format!(":{view} list.item"));
            let actual = parse_command(&line)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::plain(),
                )
                .output;
            assert_eq!(actual, expected, "{line}");
        }
    }

    #[test]
    fn single_component_fqn_preserves_alias_expressions_and_unresolved_names() {
        let mut session = single_component_fqn_session();
        let found = resolve_name(&session, "list.item").expect("exact loaded item");
        assert_eq!(found.module_path, "list");
        assert_eq!(resolve_name(&session, "item").unwrap().module_path, "app");
        assert_eq!(cmd_pure_name(&session, "item"), "impure");
        let alias_type = cmd_type_expression(&mut session, "list.item", Palette::plain());
        assert!(alias_type.starts_with("list.item : "), "{alias_type}");
        assert_ne!(alias_type, "list.item : . -> .");
        for (input, expected) in [
            (":type list.alias_only", "list.alias_only : . -> ."),
            (":pure list.alias_only", "impure"),
            (":normalize list.item((), ())", "()"),
        ] {
            let actual = parse_command(input)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::plain(),
                )
                .output;
            assert_eq!(actual, expected, "{input}");
        }
        for name in [
            "list.alias_only",
            "list.missing",
            "missing.item",
            "list.item.extra",
            "list.",
        ] {
            assert!(resolve_name(&session, name).is_none(), "{name}");
            assert!(cmd_source(&session, name, Palette::plain()).contains("did not resolve"));
        }
    }

    #[test]
    fn help_text_lists_every_command() {
        let h = help_text();
        for c in CANONICAL_COMMANDS {
            assert!(h.contains(c), "help should mention `:{c}`");
        }
        // `:help`'s second short form shows in the rendered block.
        assert!(h.contains(":?"), "help should advertise the `:?` alias");
    }

    #[test]
    fn display_spellings_lists_full_command_first() {
        // Every command leads with its full name and follows with its
        // abbreviation(s), regardless of which spelling is canonical: the
        // short-canonical commands (`t`, `ls`, `mods`, `refs`) list
        // long-first just like the long-canonical ones.
        assert_eq!(display_spellings("mods"), ["modules", "mods"]);
        assert_eq!(display_spellings("t"), ["type", "t"]);
        assert_eq!(display_spellings("ls"), ["list", "ls"]);
        assert_eq!(display_spellings("refs"), ["references", "refs"]);
        assert_eq!(display_spellings("enter"), ["enter"]);
        assert_eq!(display_spellings("normalize"), ["normalize", "norm"]);
        // Help's two short forms follow the full name in declaration order.
        assert_eq!(display_spellings("help"), ["help", "h", "?"]);
        // A command with no synonym is a singleton.
        assert_eq!(display_spellings("doc"), ["doc"]);
    }

    #[test]
    fn help_text_renders_every_summary() {
        // `help_text` renders from `HELP_SECTIONS`, the same table the
        // popup menu reads; every canonical command's summary appears in
        // the rendered help block.
        let h = help_text();
        for c in CANONICAL_COMMANDS {
            let summary = command_summary(c).unwrap_or_else(|| panic!("no summary for `:{c}`"));
            assert!(
                h.contains(summary),
                "help should render the `:{c}` summary {summary:?}"
            );
        }
    }

    #[test]
    fn pure_help_usage_completion_and_mode_share_the_dual_input_contract() {
        let help = help_text();
        let pure_row = help
            .lines()
            .find(|line| line.trim_start().starts_with(":pure"))
            .expect("`:pure` help row");
        assert!(pure_row.contains("<name-or-expression>"), "got: {pure_row}");
        assert!(
            usage_for("pure").contains("<name-or-expression>"),
            "got: {}",
            usage_for("pure")
        );
        assert_eq!(completion_shape("pure"), CompletionShape::NameOrFqn);
        assert_eq!(command_mode("pure"), Some(CommandMode::NameOrExpression));
    }

    #[test]
    fn command_summary_known_and_unknown() {
        // A canonical command yields its one-line summary.
        assert_eq!(
            command_summary("enter"),
            Some("work in a module with its private names in scope")
        );
        assert_eq!(command_summary("quit"), Some("leave the REPL"));
        // A synonym is not a canonical name — the caller folds it first.
        assert_eq!(command_summary("q"), None);
        // An unknown command has no summary.
        assert_eq!(command_summary("frobnicate"), None);
    }

    // ── bare-input dispatch ──────────────────────────────────────────────────

    #[test]
    fn doc_parse_accepts_bare_names() {
        // Identifier, dotted path, operator, parenthesized operator.
        assert_eq!(doc_parse("foo"), Some("foo".to_owned()));
        assert_eq!(doc_parse("X.a.b"), Some("X.a.b".to_owned()));
        assert_eq!(doc_parse("+"), Some("+".to_owned()));
        assert_eq!(doc_parse("(+)"), Some("+".to_owned()));
    }

    #[test]
    fn doc_parse_rejects_compound_expressions() {
        // Literals, applications, operator expressions — not bare names.
        assert_eq!(doc_parse("42"), None);
        assert_eq!(doc_parse("\"hi\""), None);
        assert_eq!(doc_parse("foo()"), None);
        assert_eq!(doc_parse("1 + 2"), None);
    }

    #[test]
    fn expr_parse_accepts_kio_expressions() {
        // Vanilla session (no current module) — operator-free
        // expressions still parse via the fallback wrap.
        let s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        assert!(expr_parse(&s, "42").is_some());
        assert!(expr_parse(&s, "\"hi\"").is_some());
        assert!(expr_parse(&s, "()").is_some());
        assert!(expr_parse(&s, "foo()").is_some());
    }

    // (operator-expression parsing against the current module is
    // covered by the integration test `repl_bare_compound_runs_normalize`;
    // unit-testing it here would need a full `Session::refresh()` to
    // populate the source cache, which `session_with` skips.)

    #[test]
    fn expr_parse_rejects_garbage() {
        // Two bare idents juxtaposed don't parse as a Kio expression.
        let s = Session::new(std::path::PathBuf::from("/tmp/pkg"));
        assert!(expr_parse(&s, "hello world").is_none());
        // Empty input.
        assert!(expr_parse(&s, "").is_none());
        assert!(expr_parse(&s, "   ").is_none());
    }

    #[test]
    fn malformed_declarations_point_into_the_signature() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        let mut prompt = crate::repl_core::Prompt::default();
        for (input, position) in [
            (
                "fn abcde(a: (), b: () & (), c: () | () | ()) -> (() | ()) { () }",
                "1:13",
            ),
            ("pub pure fn foo(\n  a: ()\n) -> . { a }", "2:6"),
            ("type Pair = . & ();", "1:17"),
            ("let .(bad: ()) = ()", "1:12"),
        ] {
            let answer = parse_command(input)
                .unwrap()
                .run(&mut session, &mut prompt, Palette::Plain)
                .output;
            assert!(
                answer.contains(&format!("<repl>:{position}: error[parse-error]")),
                "{answer}"
            );
            assert!(answer.contains("write `.` for the unit type"), "{answer}");
            assert!(
                !answer.contains("not a name") && !answer.contains("mod scratch"),
                "{answer}"
            );
        }
    }

    #[test]
    fn invalid_prompt_reports_parser_cause_in_every_expression_view() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        for input in ["index(x., 0)", "index(\r\n\t\"é\", x.)"] {
            for prefix in ["", ":t ", ":pure ", ":normalize "] {
                let command = parse_command(&format!("{prefix}{input}")).expect("command parses");
                let output = command
                    .run(
                        &mut session,
                        &mut crate::repl_core::Prompt::default(),
                        Palette::Plain,
                    )
                    .output;
                let location = if input.contains('\n') { "2:9" } else { "1:9" };
                assert!(
                    output.contains("not a name or a Kio expression"),
                    "{output}"
                );
                assert!(
                    output.contains(&format!(
                        "<repl>:{location}: error[parse-error]: expected identifier"
                    )),
                    "{output}"
                );
                assert!(output.contains('^'), "{output}");
                assert!(
                    !output.contains("_expr") && !output.contains("_repl_parse_check_"),
                    "{output}"
                );
            }
        }
    }

    #[test]
    fn stray_braces_do_not_turn_expressions_into_statements() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        for input in [
            "() }",
            "let(()) }",
            "let x = (); () } extra",
            "recur foo() } extra",
        ] {
            let result = parse_command(input)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                result.contains("not a name") && !result.contains("after module"),
                "{result}"
            );
        }
    }

    #[test]
    fn incomplete_bindings_report_the_end_of_the_input() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        for input in ["let x =", "let .(x, y) =", "let x"] {
            let output = parse_command(input)
                .unwrap()
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                output.contains("the let binding is incomplete")
                    && output.contains(&format!("<repl>:1:{}:", input.len() + 1)),
                "{output}"
            );
        }
    }

    #[test]
    fn invalid_prompt_retains_lexer_cause_and_end_of_input() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        for prefix in ["", ":t ", ":pure ", ":normalize "] {
            let lexical = parse_command(&format!("{prefix}\"\\q\""))
                .expect("command parses")
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(lexical.contains("<repl>:1:"), "{lexical}");
            assert!(lexical.contains("escape"), "{lexical}");
            assert!(lexical.contains('^'), "{lexical}");
            let unclosed = parse_command(&format!("{prefix}call("))
                .expect("command parses")
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                unclosed.contains("<repl>:1:5: error[parse-error]: unterminated `(`"),
                "{unclosed}"
            );
            let incomplete = parse_command(&format!("{prefix}call."))
                .expect("command parses")
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                incomplete.contains("<repl>:1:6: error[parse-error]: the input is incomplete"),
                "{incomplete}"
            );
            assert!(incomplete.contains("  |      ^"), "{incomplete}");
            assert!(!incomplete.contains("expected `;`"), "{incomplete}");
        }
    }

    #[test]
    fn trailing_comments_do_not_change_expression_dispatch_or_submission() {
        let (_root, mut session) = session_with_analysis("main", "mod main;");
        let mut prompt = crate::repl_core::Prompt::default();
        for input in ["() // trailing comment", "( // comment\n())"] {
            assert!(expr_parse(&session, input).is_some());
            for prefix in ["", ":t ", ":normalize "] {
                let text = parse_command(&format!("{prefix}{input}"))
                    .unwrap()
                    .run(&mut session, &mut prompt, Palette::plain())
                    .output;
                assert!(
                    text.contains("()") && !text.contains("error[") && !text.contains("not a name"),
                    "{text}"
                );
            }
        }
        assert!(expr_parse(&session, "(); ()").is_none());
    }

    #[test]
    fn invalid_prompt_hides_wrapper_let_framing_without_guessing_operator_scope() {
        let (_root, mut session) = session_with_analysis("demo/main", "mod demo/main;\n");
        for prefix in ["", ":t ", ":pure ", ":normalize "] {
            let output = parse_command(&format!("{prefix}() + ()"))
                .expect("command parses")
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                output.contains(
                    "<repl>:1:4: error[parse-error]: unexpected token after the expression"
                ),
                "{output}"
            );
            assert!(
                !output.contains("let binding") && !output.contains("expected `;`"),
                "{output}"
            );
        }
        let (_root, mut session) = session_with_analysis(
            "demo/main",
            "mod demo/main;\npure fn choose(a: ., b: .) -> . { a }\nop _ + _ { impl choose }\n",
        );
        for prefix in ["", ":t ", ":pure ", ":normalize "] {
            let output = parse_command(&format!("{prefix}() + ()"))
                .expect("command parses")
                .run(
                    &mut session,
                    &mut crate::repl_core::Prompt::default(),
                    Palette::Plain,
                )
                .output;
            assert!(
                !output.contains("error") && !output.contains("not a name"),
                "{output}"
            );
            assert!(output.contains("()") || output == "pure", "{output}");
        }
    }

    #[test]
    fn invalid_bare_input_is_a_single_honest_line() {
        // Input that matches no kind drops the old `:doc`/`:normalize`
        // guess and prints one honest line pointing at `:help`.
        let out = invalid_bare_input("hello world");
        assert!(
            out.contains("hello world"),
            "should echo input, got:\n{out}"
        );
        assert!(
            out.contains("not a name or a Kio expression"),
            "got:\n{out}"
        );
        assert!(out.contains(":help"), "should point at :help, got:\n{out}");
        // The retired two-command dump must not return.
        assert!(!out.contains(":doc"), "no fixed two-command dump: {out}");
    }

    #[test]
    fn applicable_commands_dedupes_the_identifier_is_both_case() {
        // A bare identifier is both a name and an expression; `t` /
        // `normalize` appear under both kinds but list once.
        let kinds = BareInputKinds {
            name: true,
            expression: true,
            module_path: false,
        };
        let cmds = applicable_commands(kinds);
        assert_eq!(cmds.iter().filter(|c| **c == "t").count(), 1);
        assert_eq!(cmds.iter().filter(|c| **c == "normalize").count(), 1);
        assert!(cmds.contains(&"signature"));
        assert!(cmds.contains(&"doc"));
    }

    #[test]
    fn a_name_only_footer_does_not_offer_normalize() {
        let kinds = BareInputKinds {
            name: true,
            expression: false,
            module_path: false,
        };
        let cmds = applicable_commands(kinds);
        assert!(cmds.contains(&"t"));
        assert!(
            !cmds.contains(&"normalize"),
            "an FQN that is not an expression cannot be normalized: {cmds:?}"
        );
    }

    #[test]
    fn applicable_commands_follow_the_canonical_order() {
        // The footer presents commands in `CANONICAL_COMMANDS` order —
        // the same order `:help` lists them — regardless of which kind
        // contributed each command.
        let all = BareInputKinds {
            name: true,
            expression: true,
            module_path: true,
        };
        let cmds = applicable_commands(all);
        let positions: Vec<usize> = cmds
            .iter()
            .map(|c| {
                CANONICAL_COMMANDS
                    .iter()
                    .position(|k| k == c)
                    .expect("footer command is canonical")
            })
            .collect();
        let mut sorted = positions.clone();
        sorted.sort_unstable();
        assert_eq!(positions, sorted, "footer must follow :help's order");
    }

    #[test]
    fn applicable_commands_footer_shows_full_spellings() {
        // The footer renders each command's full spelling — `:type`,
        // never the short `:t` — matching `:help`'s primary column.
        let kinds = BareInputKinds {
            name: false,
            expression: true,
            module_path: false,
        };
        let footer = applicable_commands_footer(kinds, Palette::plain());
        assert!(
            footer.contains(":type") && footer.contains(":normalize"),
            "full spellings expected, got:\n{footer}"
        );
        assert!(
            !footer.contains(":t "),
            "short spelling must not appear, got:\n{footer}"
        );
    }

    #[test]
    fn applicable_commands_match_the_command_table() {
        // Every command the map names must be a real, argument-taking
        // command with the mode its kind implies — the map can't drift
        // from the `:command` table.
        let all = BareInputKinds {
            name: true,
            expression: true,
            module_path: true,
        };
        for c in applicable_commands(all) {
            let canonical = canonical_name(c.trim_start_matches(':'));
            assert!(
                CANONICAL_COMMANDS.contains(&canonical),
                "`{c}` is not a real command"
            );
        }
        // Name-kind commands accept names; expression-kind commands accept
        // expressions. The dual `:t` mode belongs to both sets.
        let name_only = BareInputKinds {
            name: true,
            ..BareInputKinds::default()
        };
        for c in applicable_commands(name_only) {
            let canonical = canonical_name(c.trim_start_matches(':'));
            assert!(
                command_mode(canonical).is_some_and(CommandMode::accepts_name),
                "`{c}` does not accept a name"
            );
        }
        let expression_only = BareInputKinds {
            expression: true,
            ..BareInputKinds::default()
        };
        for c in applicable_commands(expression_only) {
            let canonical = canonical_name(c.trim_start_matches(':'));
            assert!(
                command_mode(canonical).is_some_and(CommandMode::accepts_expression),
                "`{c}` does not accept an expression"
            );
        }
    }

    #[test]
    fn operator_query_identity_preserves_slots_and_tail() {
        use crate::ast::{Op, OpBody};
        let m = crate::pass::parser::parse(
            "mod pkg/a;
pub fn cond(x: ., y: ., z: .) -> . { x }
op _ ? _ : __ { impl cond; };
",
        )
        .expect("parses");
        let op = m.items.iter().find_map(|it| match it {
            Item::Op(o, _) => Some((**o).clone()),
            _ => None,
        });
        let op: Op<Surface> = op.expect("the module declares an op");
        // The ternary `_ ? _ : __` spells `?:`.
        assert_eq!(crate::pass::parser::op_name(&op.body), "op _ ? _ : __");
        // A pattern with no tokens is not a spellable operator.
        assert!(matches!(op.body, OpBody::Normal { .. }));
    }

    #[test]
    fn repl_operator_query_normalizes_to_canonical_name() {
        // The REPL resolves an operator by its canonical name, parsing
        // the user's argument through the same parser the `import` clause
        // uses — so spacing variations of the same name resolve, and
        // the canonical form is the comparison key.
        use crate::ast::{Item, OpBody};
        let m = crate::pass::parser::parse(
            "mod pkg/a;
pub fn cond(x: ., y: ., z: .) -> . { x }
op _ ? _ : __ { impl cond; };
",
        )
        .expect("parses");
        let body = m
            .items
            .iter()
            .find_map(|it| match it {
                Item::Op(o, _) => Some(o.body.clone()),
                _ => None,
            })
            .expect("op");
        assert!(matches!(body, OpBody::Normal { .. }));
        let name = crate::pass::parser::op_name(&body);
        assert_eq!(name, "op _ ? _ : __");
        // Both a tight and a spaced spelling of the name normalize to
        // the op's one name — the REPL would match either.
        for typed in ["op _ ? _ : __", "op _  ? _ :  __"] {
            let parsed = crate::pass::parser::parse_operator_grammar(typed)
                .unwrap_or_else(|e| panic!("parse failed for {typed:?}: {e:?}"));
            assert_eq!(parsed.render(), name, "for input {typed:?}");
        }
    }

    // ── command input modes ──────────────────────────────────────────────────

    #[test]
    fn command_mode_records_the_value_and_entity_categories() {
        // `:t` and `:pure` accept either category, `:normalize` is
        // expression-only, declared-entity slots take a name/FQN, and
        // no-argument commands have no input mode.
        assert_eq!(command_mode("t"), Some(CommandMode::NameOrExpression));
        assert_eq!(command_mode("pure"), Some(CommandMode::NameOrExpression));
        assert_eq!(command_mode("normalize"), Some(CommandMode::Expression));
        for fqn in [
            "enter",
            "undef",
            "ls",
            "signature",
            "doc",
            "source",
            "which",
            "refs",
        ] {
            assert_eq!(command_mode(fqn), Some(CommandMode::Fqn), "for {fqn}");
        }
        for none in ["mods", "scope", "help", "quit", "reset"] {
            assert_eq!(command_mode(none), None, "for {none}");
        }
        for command in ["t", "pure"] {
            let dual = command_mode(command).expect("dual query input mode");
            assert!(dual.accepts_name(), "for :{command}");
            assert!(dual.accepts_expression(), "for :{command}");
        }
    }

    #[test]
    fn command_mode_partitions_every_arg_taking_command() {
        // The value-vs-entity seam must cover exactly the argument-taking
        // commands `completion_shape` recognizes — no command is left
        // without a committed mode, none gains a spurious one.
        for canonical in CANONICAL_COMMANDS {
            let takes_arg = completion_shape(canonical) != CompletionShape::None;
            assert_eq!(
                command_mode(canonical).is_some(),
                takes_arg,
                "mode/shape disagree on whether `:{canonical}` takes an argument"
            );
        }
    }

    // ── fallible sibling-command correction ──────────────────────────────────

    #[test]
    fn fqn_in_expression_slot_suggests_the_entity_views() {
        // A slash FQN handed to a value slot: the shape test fires
        // and the hint names `:signature` / `:doc`.
        let hint = mode_mismatch_hint(CommandMode::Expression, "foo/bar.Baz")
            .expect("a slash FQN trips the FQN-shape hint");
        assert!(hint.contains(":signature foo/bar.Baz"), "got: {hint}");
        assert!(hint.contains(":doc foo/bar.Baz"), "got: {hint}");
    }

    #[test]
    fn non_fqn_names_in_expression_slot_do_not_suggest() {
        // Bare and dotted-only names are legitimate value/member
        // references — they must NOT trip the FQN-shape hint.
        assert_eq!(mode_mismatch_hint(CommandMode::Expression, "foo"), None);
        assert_eq!(mode_mismatch_hint(CommandMode::Expression, "foo.Bar"), None);
    }

    #[test]
    fn compound_expression_in_fqn_slot_suggests_the_value_views() {
        // An operator expression handed to an entity slot: the hint
        // names `:type` / `:normalize`.
        let hint = mode_mismatch_hint(CommandMode::Fqn, "1 + 2")
            .expect("a compound expression trips the expression-shape hint");
        assert!(hint.contains(":type 1 + 2"), "got: {hint}");
        assert!(hint.contains(":normalize 1 + 2"), "got: {hint}");
    }

    #[test]
    fn fqn_in_fqn_slot_does_not_suggest() {
        // A name handed to the slot it belongs in is no mismatch.
        assert_eq!(mode_mismatch_hint(CommandMode::Fqn, "foo.Bar"), None);
        assert_eq!(mode_mismatch_hint(CommandMode::Fqn, "foo"), None);
    }

    #[test]
    fn compound_expression_in_expression_slot_does_not_suggest() {
        // An expression handed to a value slot is no mismatch — a
        // failed `:normalize 1 + 2` reports the type error alone.
        assert_eq!(mode_mismatch_hint(CommandMode::Expression, "1 + 2"), None);
    }

    #[test]
    fn name_or_expression_slot_never_suggests_a_sibling_view() {
        assert_eq!(
            mode_mismatch_hint(CommandMode::NameOrExpression, "foo/bar.Baz"),
            None
        );
        assert_eq!(
            mode_mismatch_hint(CommandMode::NameOrExpression, "1 + 2"),
            None
        );
    }

    #[test]
    fn correction_is_gated_on_failure_not_on_shape_alone() {
        // The hint never overrides a command that *succeeds* in its own
        // mode: `:signature add` resolves, so its output carries no
        // sibling suggestion even though `add` is a bare name.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn add(x: ., y: .) -> . { x }\n")]);
        let out = cmd_signature(&s, "add", Palette::plain());
        assert!(out.contains("fn add"), "got: {out}");
        assert!(!out.contains(":type"), "no sibling hint on success: {out}");
    }

    #[test]
    fn signature_on_a_compound_expression_appends_the_value_view_hint() {
        // `:signature 1 + 2` fails to resolve (a compound expression is
        // not a declared entity); the failure diagnostic carries the
        // `:type` / `:normalize` suggestion.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        let out = cmd_signature(&s, "1 + 2", Palette::plain());
        assert!(out.contains("did not resolve"), "own-mode failure: {out}");
        assert!(out.contains(":type 1 + 2"), "sibling hint present: {out}");
    }

    #[test]
    fn type_on_an_unresolved_qualified_name_stays_in_its_name_branch() {
        // `:t` deliberately accepts FQNs as names. If one does not resolve,
        // and no `/` operator makes the tokens an expression, report that
        // failure without pretending it was a mode mismatch.
        let mut s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        let out = Command::Type("pkg/b.Thing".to_owned())
            .run(
                &mut s,
                &mut crate::repl_core::Prompt::default(),
                Palette::plain(),
            )
            .output;
        assert!(out.contains("did not resolve"), "own-mode failure: {out}");
        assert!(
            !out.contains(":signature pkg/b.Thing"),
            "a dual-mode name failure received a mismatch hint: {out}"
        );
    }

    #[test]
    fn which_on_a_compound_expression_appends_the_value_view_hint() {
        // `:which 1 + 2` finds nothing; the locator failure suggests the
        // value views. `:which` stays a pure locator — the hint is the
        // only thing it adds, never a kind report.
        let s = session_with(&[("pkg/a", "mod pkg/a;\npub fn run() -> . { () }\n")]);
        let out = cmd_which(&s, "1 + 2");
        assert!(out.contains("no loaded module declares"), "own-mode: {out}");
        assert!(out.contains(":type 1 + 2"), "sibling hint: {out}");
    }
}
