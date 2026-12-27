//! Public command inventory for top-level help, spelling hints and completions.

use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Package,
    Development,
    Tools,
    Help,
}

pub(super) struct Subcommand {
    pub(super) name: &'static str,
    group: Group,
    summary: &'static str,
    prime: bool,
    pub(super) flags: &'static [&'static str],
    pub(super) subs: &'static [&'static str],
}

pub(super) const SIG_OPERATIONS: &[&str] = &["stage", "commit", "uncommit", "status", "log"];

pub(super) const COMMANDS: &[Subcommand] = &[
    Subcommand {
        name: "init",
        group: Group::Package,
        summary: "Create a Kio package",
        prime: false,
        flags: super::init::options::INIT_FLAGS,
        subs: &[],
    },
    Subcommand {
        name: "setup",
        group: Group::Package,
        summary: "Inspect or change project integrations",
        prime: false,
        flags: super::init::options::SETUP_FLAGS,
        subs: &[],
    },
    Subcommand {
        name: "explain",
        group: Group::Help,
        summary: "Explain a diagnostic keyword or exit code",
        prime: false,
        flags: &[],
        subs: &[],
    },
    Subcommand {
        name: "manual",
        group: Group::Help,
        summary: "Read the bundled documentation offline",
        prime: false,
        flags: &[],
        subs: &["ls", "tree", "cat", "skill", "export"],
    },
    Subcommand {
        name: "check",
        group: Group::Development,
        summary: "Typecheck a package or selected modules",
        prime: true,
        flags: &[
            "--deny-warnings",
            "--ignore-warning",
            "--linger",
            "--timings",
            "--timings=modules",
            "--timings=macros",
        ],
        subs: &[],
    },
    Subcommand {
        name: "build",
        group: Group::Development,
        summary: "Generate code for the selected targets",
        prime: true,
        flags: &[
            "--package",
            "--pkg",
            "--skip-unsupported-targets",
            "--check",
            "--ignore-warning",
        ],
        subs: &[],
    },
    Subcommand {
        name: "fmt",
        group: Group::Development,
        summary: "Format Kio source files",
        prime: true,
        flags: &["--check", "-"],
        subs: &[],
    },
    Subcommand {
        name: "test",
        group: Group::Development,
        summary: "Check equiv declarations",
        prime: false,
        flags: &["--include-deps", "--ignore-warning"],
        subs: &[],
    },
    Subcommand {
        name: "sig",
        group: Group::Development,
        summary: "Inspect and record changes to a package's public interface",
        prime: true,
        flags: &[
            "--force",
            "--stdout",
            "-m",
            "--message",
            "--breaking",
            "--since",
            "--ignore-warning",
        ],
        subs: SIG_OPERATIONS,
    },
    Subcommand {
        name: "doc",
        group: Group::Development,
        summary: "Check examples, format snippets or build documentation",
        prime: false,
        flags: &[],
        subs: &["check", "fmt", "build"],
    },
    Subcommand {
        name: "config",
        group: Group::Tools,
        summary: "Locate or show your settings",
        prime: false,
        flags: &[],
        subs: &["path", "show"],
    },
    Subcommand {
        name: "cache",
        group: Group::Package,
        summary: "Inspect package caches and shared Git downloads",
        prime: true,
        flags: &[],
        subs: &["info", "path", "gc", "clear"],
    },
    Subcommand {
        name: "dep",
        group: Group::Package,
        summary: "Fetch, remap or update dependencies",
        prime: true,
        flags: &[],
        subs: &["fetch", "remap", "update"],
    },
    Subcommand {
        name: "clean",
        group: Group::Package,
        summary: "Remove selected package files",
        prime: true,
        flags: &[],
        subs: &["build", "dep", "doc"],
    },
    #[cfg(feature = "lsp")]
    Subcommand {
        name: "lsp",
        group: Group::Tools,
        summary: "Run the language server",
        prime: false,
        flags: &[],
        subs: &[],
    },
    #[cfg(feature = "lsp")]
    Subcommand {
        name: "query",
        group: Group::Tools,
        summary: "Ask about a position in a saved source file",
        prime: false,
        flags: &["--linger"],
        subs: super::query::OPERATIONS,
    },
    #[cfg(feature = "repl")]
    Subcommand {
        name: "view",
        group: Group::Tools,
        summary: "Read source with types and diagnostics",
        prime: false,
        flags: &["-P", "--linger"],
        subs: &[],
    },
    #[cfg(feature = "repl")]
    Subcommand {
        name: "repl",
        group: Group::Tools,
        summary: "Explore modules and expressions interactively",
        prime: false,
        flags: &["--linger"],
        subs: &[],
    },
    Subcommand {
        name: "completions",
        group: Group::Tools,
        summary: "Print a shell completion script",
        prime: false,
        flags: &[],
        subs: &["bash", "zsh", "fish"],
    },
];

pub(super) const DOC_FMT_FLAGS: &[&str] = &["--check"];
pub(super) const DOC_BUILD_FLAGS: &[&str] = &["--format", "--check"];

fn visible(prime_only: bool) -> impl Iterator<Item = &'static Subcommand> {
    COMMANDS
        .iter()
        .filter(move |entry| !prime_only || entry.prime)
}

pub(crate) fn names(prime_only: bool) -> Vec<&'static str> {
    visible(prime_only).map(|entry| entry.name).collect()
}

pub(crate) fn usage(prime_only: bool) -> String {
    let command = if prime_only { "kio-prime" } else { "kio" };
    let mut text = format!("Usage: {command} <subcommand> [args]\n\n");
    if prime_only {
        text.push_str("Compile Kio' source. Surface-only syntax is rejected.\n\n");
    }
    text.push_str("Subcommands:\n");
    for (group, title) in [
        (Group::Package, "Package"),
        (Group::Development, "Development"),
        (Group::Tools, "Tools"),
        (Group::Help, "Help"),
    ] {
        let mut entries = visible(prime_only)
            .filter(|entry| entry.group == group)
            .peekable();
        if entries.peek().is_none() {
            continue;
        }
        writeln!(text, "\n{title}").unwrap();
        for entry in entries {
            writeln!(text, "  {:12} {}", entry.name, entry.summary).unwrap();
        }
    }
    text.push_str("\nOptions:\n  --no-cache      Disable Kio's persistent compilation caches\n  -h, --help      Show help\n  -V, --version   Show the compiler version\n\n");
    writeln!(text, "Run {command} <subcommand> --help for details.").unwrap();
    text.push_str("See {base}/specs/cli.md for full command behavior.");
    text
}
