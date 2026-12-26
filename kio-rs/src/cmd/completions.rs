//! Implementation of `kio completions <shell>`.
//!
//! Prints a shell completion script for `bash`, `zsh`, or `fish` to
//! stdout. The user pipes or installs the output per their shell's
//! convention (see the quick-start guide linked from `--help`).
//!
//! The scripts are **static**: they complete the fixed CLI grammar —
//! command and subcommand names, the `completions` shell names and the
//! flags each command accepts. A path or source/module selector slot
//! falls back to the shell's default filename completion. Build package
//! and target name slots suppress filenames. The scripts do not read
//! the package on disk. After upgrading `kio`, the user re-runs
//! `kio completions <shell>` to pick up new commands.
//!
//! The completed surface is assembled at runtime from [`grammar`] so
//! it tracks the cfg-gated subcommands: a build without the `lsp`
//! feature emits a script that does not complete `lsp`, the same way
//! the top-level `--help` omits the `lsp` line.

use crate::exit_code::ExitCode;

const HELP_TEMPLATE: &str = "Usage: kio completions <shell>

Print a shell completion script for `kio` to stdout.

<shell> is one of:
  bash          Bourne-Again Shell.
  zsh           Z Shell.
  fish          Friendly Interactive Shell.

The script completes commands, subcommands, shell names and flags.
Source paths and module selectors use the shell's filename completion.
Build package and target name slots suppress filenames. The script
does not read the package on disk. Run this command again after
upgrading `kio` to pick up new commands.

Install per your shell's convention — see the guide linked below for
copy-paste snippets.

Options:
  -h, --help    Show this help and exit.

Exit codes (per {base}/specs/exit-codes.md): 0 on success; 2 on CLI
usage error (missing shell argument, unknown shell, unknown flag,
extra arguments).

See {base}/specs/cli.md#kio-completions-shell for full command behavior.";

use super::grammar;

/// Dispatch for `kio completions <shell>`.
pub fn run(args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        crate::help::print(HELP_TEMPLATE, false);
        return ExitCode::Success;
    }
    let positional: Vec<&str> = args.iter().map(String::as_str).collect();
    let shell = match positional.as_slice() {
        [shell] => *shell,
        [] => {
            eprintln!("error: `kio completions` requires a shell argument (bash, zsh, or fish)");
            eprintln!();
            eprintln!(
                "{}",
                crate::help::render(
                    HELP_TEMPLATE,
                    false,
                    crate::diagnostic::ColorMode::for_stderr()
                )
            );
            return ExitCode::Usage;
        }
        _ => {
            eprintln!(
                "error: `kio completions` takes exactly one shell argument, got {}",
                positional.len()
            );
            eprintln!();
            eprintln!(
                "{}",
                crate::help::render(
                    HELP_TEMPLATE,
                    false,
                    crate::diagnostic::ColorMode::for_stderr()
                )
            );
            return ExitCode::Usage;
        }
    };
    let script = match shell {
        "bash" => render_bash(),
        "zsh" => render_zsh(),
        "fish" => render_fish(),
        other => {
            eprintln!("error: unknown shell: {other} (expected bash, zsh, or fish)");
            eprintln!();
            eprintln!(
                "{}",
                crate::help::render(
                    HELP_TEMPLATE,
                    false,
                    crate::diagnostic::ColorMode::for_stderr()
                )
            );
            return ExitCode::Usage;
        }
    };
    print!("{script}");
    ExitCode::Success
}

/// The top-level subcommand words, space-joined, for this build.
fn subcommand_words() -> String {
    grammar::COMMANDS
        .iter()
        .map(|s| s.name)
        .collect::<Vec<_>>()
        .join(" ")
}

fn warning_keywords() -> String {
    crate::codes::ProblemCode::ALL
        .iter()
        .filter(|code| code.is_warning())
        .map(|code| code.keyword())
        .collect::<Vec<_>>()
        .join(" ")
}

fn operation_flags(command: &str, operation: &str) -> &'static [&'static str] {
    match (command, operation) {
        ("clean", "doc") => &["--dry-run", "--format=html", "--format=md"],
        ("clean", "build") => &["--dry-run", "--package", "--pkg"],
        ("dep", "fetch") | ("clean", "dep") => &["--dry-run", "--ignore-warning"],
        ("dep", "update") => &["--allow-breaking", "--ignore-warning"],
        _ => unreachable!("missing flags for {command} {operation}"),
    }
}

fn timing_views(flags: &[&str]) -> String {
    flags
        .iter()
        .filter_map(|flag| flag.strip_prefix("--timings="))
        .collect::<Vec<_>>()
        .join(" ")
}

fn cache_names() -> String {
    let mut names = "pkg dep dep/repo dep/checkout".to_owned();
    for family in crate::cache::gc::CacheFamily::all() {
        names.push_str(" pkg/");
        names.push_str(family.name());
    }
    names
}

/// Render the bash completion script.
///
/// The function name (`_kio`) is the conventional `_<prog>` form
/// `complete -F` expects. The completer walks `COMP_WORDS` to find
/// the active subcommand, then offers that subcommand's sub-words and
/// flags; with no subcommand chosen yet it offers the top-level
/// subcommand set. Filename completion excludes build name slots.
fn render_bash() -> String {
    let mut out = String::new();
    out.push_str("# bash completion for kio. Source this file, or install it where\n");
    out.push_str("# your bash-completion setup loads per-command scripts (commonly\n");
    out.push_str("# /etc/bash_completion.d/ or $XDG_DATA_HOME/bash-completion/completions/kio).\n");
    out.push_str("_kio() {\n");
    out.push_str("    local cur prev words cword\n");
    out.push_str("    _init_completion 2>/dev/null || {\n");
    out.push_str("        cur=\"${COMP_WORDS[COMP_CWORD]}\"\n");
    out.push_str("        prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n");
    out.push_str("        words=(\"${COMP_WORDS[@]}\")\n");
    out.push_str("        cword=$COMP_CWORD\n");
    out.push_str("    }\n\n");
    out.push_str(&format!(
        "    local subcommands=\"{}\"\n",
        subcommand_words()
    ));
    out.push_str("    local sub=\"\"\n");
    out.push_str("    local i\n");
    out.push_str("    for ((i=1; i < cword; i++)); do\n");
    out.push_str("        case \"${words[i]}\" in\n");
    out.push_str("            -*) ;;\n");
    out.push_str("            *) sub=\"${words[i]}\"; break ;;\n");
    out.push_str("        esac\n");
    out.push_str("    done\n\n");
    out.push_str("    if [ -z \"$sub\" ]; then\n");
    out.push_str(
        "        COMPREPLY=( $(compgen -W \"$subcommands -h --help -V --version\" -- \"$cur\") )\n",
    );
    out.push_str("        return 0\n");
    out.push_str("    fi\n\n");
    out.push_str("    case \"$sub\" in\n");
    for s in grammar::COMMANDS {
        if matches!(s.name, "clean" | "dep") {
            out.push_str(&format!(
                "        {})\n            local choices='{} -h --help'\n",
                s.name,
                s.subs.join(" ")
            ));
            out.push_str("            if (( cword > i + 1 )); then\n                case \"${words[i+1]}\" in\n");
            for operation in s.subs {
                let flags = operation_flags(s.name, operation).join(" ");
                out.push_str(&format!(
                    "                    {operation}) choices='{flags} -h --help' ;;\n"
                ));
            }
            out.push_str("                    *) choices='' ;;\n                esac\n");
            out.push_str(&format!("                if [[ $prev = --ignore-warning && $choices = *--ignore-warning* ]]; then choices='{}'; fi\n", warning_keywords()));
            if s.name == "clean" {
                out.push_str(r#"                case "${words[i+1]}" in
                    doc)
                        if [[ $prev = --format || ( $prev = "=" && ${words[cword-2]} = --format ) ]]; then
                            choices='html md'
                        fi ;;
                    build)
                        if [[ $prev = --package || $prev = --pkg ]]; then choices=''; fi ;;
                esac
"#);
            }
            out.push_str("            fi\n            COMPREPLY=( $(compgen -W \"$choices\" -- \"$cur\" || true) )\n            ;;\n");
            continue;
        }
        if s.name == "cache" {
            out.push_str(&format!(
                r#"        cache)
            local choices='{} -h --help'
            if (( cword > i + 1 )); then
                choices='{} -h --help'
                case "${{words[i+1]}}" in
                    gc) choices="$choices --dry-run --max-size --max-age" ;;
                    clear) choices="$choices --dry-run" ;;
                esac
            fi
            COMPREPLY=( $(compgen -W "$choices" -- "$cur") )
            ;;
"#,
                s.subs.join(" "),
                cache_names()
            ));
            continue;
        }
        if s.name == "manual" {
            out.push_str("        manual)\n");
            out.push_str("            if (( cword == i + 1 )); then\n");
            out.push_str("                COMPREPLY=( $(compgen -W 'ls tree cat skill export -h --help' -- \"$cur\") )\n");
            out.push_str("            elif [ \"${words[i+1]}\" = export ]; then\n");
            out.push_str("                if [ \"$prev\" = --format ]; then\n");
            out.push_str("                    COMPREPLY=( $(compgen -W 'tar.gz-concat tar tar.gz' -- \"$cur\") )\n");
            out.push_str("                else\n");
            out.push_str("                    COMPREPLY=( $(compgen -W '--format=tar.gz-concat --format=tar --format=tar.gz -h --help' -- \"$cur\") )\n");
            out.push_str("                fi\n");
            out.push_str("            else\n");
            out.push_str("                COMPREPLY=( $(compgen -W '-h --help' -- \"$cur\") )\n");
            out.push_str("            fi\n            ;;\n");
            continue;
        }
        let mut words: Vec<String> = s.subs.iter().map(|w| (*w).to_owned()).collect();
        for f in s.flags {
            words.push((*f).to_owned());
        }
        if s.name == "doc" {
            out.push_str(r#"        doc)
            local choices='check fmt build -h --help'
            case "${words[i+1]}" in
                build)
                    if [[ $prev = --format || ( $prev = "=" && ${words[cword-2]} = --format ) ]]; then
                        choices='html md'
                    else
                        choices='--format=html --format=md --check -h --help'
                    fi ;;
                fmt) choices='--check -h --help' ;;
                check) choices='-h --help' ;;
            esac
            COMPREPLY=( $(compgen -W "$choices" -- "$cur" || true) )
            ;;
"#);
            continue;
        }
        words.push("-h".to_owned());
        words.push("--help".to_owned());
        out.push_str(&format!("        {})\n", s.name));
        if s.flags.contains(&"--timings") {
            // Bash normally treats '=' as a word break. A space after the
            // bare flag starts a module selector, never a timing view.
            out.push_str(&format!(
                r#"            if [[ $prev = "=" && ${{words[cword-2]}} = --timings ]]; then
                COMPREPLY=( $(compgen -W '{}' -- "$cur" || true) )
                return 0
            fi
"#,
                timing_views(s.flags)
            ));
        }
        if matches!(s.name, "build" | "sig") {
            out.push_str("            local operand=''\n");
            out.push_str("            for ((i=i+1; i < cword; i++)); do\n");
            out.push_str("                if [ -n \"$operand\" ]; then operand=''; continue; fi\n");
            out.push_str("                case \"${words[i]}\" in\n");
            if s.name == "build" {
                out.push_str("                    --) COMPREPLY=(); return 0 ;;\n");
                out.push_str("                    --package|--pkg) operand=name ;;\n");
            } else {
                out.push_str("                    -m|--message|--since) operand=value ;;\n");
            }
            out.push_str("                    --ignore-warning) operand=warning ;;\n");
            out.push_str("                esac\n            done\n");
            out.push_str("            case \"$operand\" in\n");
            out.push_str(&format!("                warning) COMPREPLY=( $(compgen -W '{}' -- \"$cur\" || true) ); return 0 ;;\n", warning_keywords()));
            out.push_str(
                "                name|value) COMPREPLY=(); return 0 ;;\n            esac\n",
            );
        } else if s.flags.contains(&"--ignore-warning") {
            out.push_str(&format!("            if [ \"$prev\" = --ignore-warning ]; then COMPREPLY=( $(compgen -W '{}' -- \"$cur\" || true) ); return 0; fi\n", warning_keywords()));
        }
        // An unmatched target prefix is a valid empty completion under errexit.
        let empty_match = if s.name == "build" { " || true" } else { "" };
        out.push_str(&format!(
            "            COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\"{empty_match}) )\n",
            words.join(" ")
        ));
        out.push_str("            ;;\n");
    }
    out.push_str("        *)\n");
    out.push_str("            COMPREPLY=( $(compgen -f -- \"$cur\") )\n");
    out.push_str("            ;;\n");
    out.push_str("    esac\n");
    out.push_str("    return 0\n");
    out.push_str("}\n");
    out.push_str("complete -F _kio kio\n");
    out
}

/// Render the zsh completion script.
///
/// Uses the `#compdef` autoload header plus a `_arguments`-driven
/// state machine. The first positional offers the subcommand set;
/// each subcommand's second positional offers its sub-words. Build
/// name slots have no filename-completion action.
fn render_zsh() -> String {
    let mut out = String::new();
    out.push_str("#compdef kio\n");
    out.push_str("# zsh completion for kio. Install as a file named `_kio` on your\n");
    out.push_str("# $fpath (e.g. ~/.zsh/completions/_kio, with that dir added to fpath\n");
    out.push_str("# before `compinit` runs in ~/.zshrc).\n");
    out.push_str("_kio() {\n");
    out.push_str("    local -a subcommands\n");
    out.push_str("    subcommands=(\n");
    for s in grammar::COMMANDS {
        out.push_str(&format!("        '{}'\n", s.name));
    }
    out.push_str("    )\n");
    out.push_str("    local curcontext=\"$curcontext\" state line\n");
    out.push_str("    local original_current=$CURRENT\n");
    out.push_str("    local -a original_words\n");
    out.push_str("    original_words=(\"${words[@]}\")\n");
    out.push_str("    _arguments -C \\\n");
    out.push_str("        '1: :->subcmd' \\\n");
    out.push_str("        '*::arg:->args'\n\n");
    out.push_str("    case $state in\n");
    out.push_str("        subcmd)\n");
    out.push_str("            _describe -t subcommands 'kio subcommand' subcommands\n");
    out.push_str("            ;;\n");
    out.push_str("        args)\n");
    out.push_str("            case $line[1] in\n");
    for s in grammar::COMMANDS {
        out.push_str(&format!("                {})\n", s.name));
        if matches!(s.name, "clean" | "dep") {
            out.push_str(&format!(
                "                    local idx=${{original_words[(i){}]}}\n",
                s.name
            ));
            out.push_str(&format!("                    if (( original_current == idx + 1 )); then\n                        compadd -- {} -h --help\n                    else\n",s.subs.join(" ")));
            out.push_str("                        case \"$original_words[idx+1]\" in\n");
            for operation in s.subs {
                let flags = operation_flags(s.name, operation);
                out.push_str(&format!("                            {operation})\n"));
                if flags.contains(&"--format=html") {
                    out.push_str("                                if [[ $original_words[original_current-1] == --format ]]; then compadd -- html md; return; fi\n");
                }
                if flags.contains(&"--package") {
                    out.push_str("                                if [[ $original_words[original_current-1] == --package || $original_words[original_current-1] == --pkg ]]; then return 0; fi\n");
                }
                if flags.contains(&"--ignore-warning") {
                    out.push_str(&format!("                                if [[ $original_words[original_current-1] == --ignore-warning ]]; then\n                                    _values 'warning keyword' {}\n                                    return\n                                fi\n",warning_keywords()));
                }
                out.push_str(&format!(
                    "                                compadd -- {} -h --help ;;\n",
                    flags.join(" ")
                ));
            }
            out.push_str(
                "                        esac\n                    fi\n                    ;;\n",
            );
            continue;
        }
        if s.name == "cache" {
            out.push_str(&format!(
                r#"                    local ci=${{original_words[(i)cache]}}
                    if (( original_current == ci + 1 )); then
                        compadd -- {} -h --help
                    else
                        compadd -- {} -h --help
                        case "$original_words[ci+1]" in
                            gc) compadd -- --dry-run --max-size --max-age ;;
                            clear) compadd -- --dry-run ;;
                        esac
                    fi
                    ;;
"#,
                s.subs.join(" "),
                cache_names()
            ));
            continue;
        }
        if s.name == "doc" {
            out.push_str(r#"                    local di=${original_words[(i)doc]}
                    if (( original_current == di + 1 )); then
                        _values 'doc operation' check fmt build
                    elif [[ $original_words[di+1] == build ]]; then
                        words=("${original_words[@]:$di}")
                        CURRENT=$((original_current - di))
                        _arguments '*--format=[select a documentation format]:format:(html md)' '--check[compare generated files]' '-h[show help]' '--help[show help]'
                    elif [[ $original_words[di+1] == fmt ]]; then
                        _arguments '--check[check formatting]' '*:path:_files'
                    else
                        _files
                    fi
                    ;;
"#);
            continue;
        }
        if s.name == "manual" {
            out.push_str("                    local manual_index=${original_words[(i)manual]}\n");
            out.push_str(
                "                    if (( original_current == manual_index + 1 )); then\n",
            );
            out.push_str(
                "                        _values 'manual operation' ls tree cat skill export\n",
            );
            out.push_str(
                "                    elif [[ $original_words[manual_index+1] == export ]]; then\n",
            );
            out.push_str(
                "                        words=(\"${original_words[@]:$manual_index}\")\n",
            );
            out.push_str(
                "                        CURRENT=$(( original_current - manual_index ))\n",
            );
            out.push_str("                        _arguments '--format=[archive format]:format:(tar.gz-concat tar tar.gz)' '-h[show help]' '--help[show help]'\n");
            out.push_str("                    else\n");
            out.push_str(
                "                        _arguments '-h[show help]' '--help[show help]'\n",
            );
            out.push_str("                    fi\n                    ;;\n");
            continue;
        }
        if s.flags.contains(&"--ignore-warning") && s.name != "build" {
            out.push_str("                    if [[ $original_words[original_current-1] == --ignore-warning ]]; then\n");
            out.push_str(&format!(
                "                        _values 'warning keyword' {}\n",
                warning_keywords()
            ));
            out.push_str("                        return\n                    fi\n");
            out.push_str(
                "                    if [[ $original_words[original_current] == -* ]]; then\n",
            );
            let flags = s.flags.join(" ");
            out.push_str(&format!("                        compadd -- {flags} -h --help\n                        return\n                    fi\n"));
        }
        if s.name == "build" {
            out.push_str("                    _arguments -S \\\n");
            out.push_str(
                "                        '*--package=[select a package by name]:package name:' \\\n",
            );
            out.push_str(
                "                        '*--pkg=[select a package by name]:package name:' \\\n",
            );
            out.push_str(&format!(
                "                        '*--ignore-warning[hide a warning kind]:keyword:({})' ",
                warning_keywords()
            ));
            out.push_str("\\\n");
            out.push_str("                        '--skip-unsupported-targets[skip unavailable backends in default selection]' \\\n");
            out.push_str("                        '--check[compare generated files without writing them]' \\\n");
            out.push_str("                        '-h[show help]' '--help[show help]' \\\n");
            out.push_str("                        '*:target name:'\n");
        } else if s.subs.is_empty() {
            // No sub-subcommands: positional slots are paths / ids the
            // script can't enumerate — fall back to filename
            // completion (or nothing for the flag-only `-h`).
            out.push_str("                    _files\n");
        } else {
            let listed = s
                .subs
                .iter()
                .map(|w| (*w).to_owned())
                .collect::<Vec<_>>()
                .join(" ");
            out.push_str(&format!(
                "                    _values '{} subcommand' {}\n",
                s.name, listed
            ));
        }
        out.push_str("                    ;;\n");
    }
    out.push_str("                *)\n");
    out.push_str("                    _files\n");
    out.push_str("                    ;;\n");
    out.push_str("            esac\n");
    out.push_str("            ;;\n");
    out.push_str("    esac\n");
    out.push_str("}\n");
    out.push_str("_kio \"$@\"\n");
    out
}

/// Render the fish completion script.
///
/// Match the command path from its first word. The same word can also
/// occur as a nested operation or as the name of a build target.
fn render_fish() -> String {
    let mut out = String::new();
    out.push_str("# fish completion for kio. Install at\n");
    out.push_str("# ~/.config/fish/completions/kio.fish (fish autoloads it).\n");
    out.push_str("complete -c kio -f\n");
    out.push_str(
        r#"function __kio_command_is
    set -l words (commandline -opc)[2..-1]
    for expected in $argv
        while test (count $words) -gt 0; and test "$words[1]" = --no-cache
            set -e words[1]
        end
        if test "$expected" = --
            test (count $words) -eq 0
            return
        end
        test (count $words) -gt 0; and test "$words[1]" = "$expected"; or return 1
        set -e words[1]
    end
    return 0
end
"#,
    );
    for s in grammar::COMMANDS {
        out.push_str(&format!(
            "complete -c kio -n '__fish_use_subcommand' -a '{}'\n",
            s.name
        ));
    }
    for s in grammar::COMMANDS {
        if s.name == "manual" {
            out.push_str("complete -c kio -n '__kio_command_is manual; and not __fish_seen_subcommand_from ls tree cat skill export' -a 'ls tree cat skill export'\n");
            out.push_str("complete -c kio -n '__kio_command_is manual; and __fish_seen_subcommand_from export' -l format -r -a 'tar.gz-concat tar tar.gz'\n");
            continue;
        }
        if matches!(s.name, "clean" | "dep") {
            out.push_str(&format!(
                "complete -c kio -n '__kio_command_is {} --' -f -a '{}'\n",
                s.name,
                s.subs.join(" ")
            ));
            for operation in s.subs {
                let flags = operation_flags(s.name, operation);
                let (formats, flags): (Vec<&str>, Vec<&str>) = flags
                    .iter()
                    .copied()
                    .partition(|flag| flag.starts_with("--format="));
                if !formats.is_empty() {
                    let names = formats
                        .iter()
                        .filter_map(|flag| flag.strip_prefix("--format="))
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.push_str(&format!("complete -c kio -n '__kio_command_is {} {operation}' -l format -r -f -a '{names}'\n",s.name));
                }
                for flag in flags {
                    let long = flag.trim_start_matches("--");
                    let argument = match long {
                        "ignore-warning" => format!(" -r -f -a '{}'", warning_keywords()),
                        "package" | "pkg" => " -r -f".to_owned(),
                        _ => String::new(),
                    };
                    out.push_str(&format!("complete -c kio -n '__kio_command_is {} {operation}' -l {long}{argument}\n",s.name));
                }
            }
            continue;
        }
        if s.name == "cache" {
            let operations = s.subs.join(" ");
            out.push_str(&format!("complete -c kio -n '__kio_command_is cache; and not __fish_seen_subcommand_from {operations}' -f -a '{operations}'\n"));
            out.push_str(&format!("complete -c kio -n '__kio_command_is cache; and __fish_seen_subcommand_from {operations}' -f -a '{}'\n",cache_names()));
            out.push_str("complete -c kio -n '__kio_command_is cache; and __fish_seen_subcommand_from gc clear' -l dry-run\n");
            for flag in ["max-size", "max-age"] {
                out.push_str(&format!("complete -c kio -n '__kio_command_is cache; and __fish_seen_subcommand_from gc' -l {flag} -r -f\n"));
            }
            continue;
        }
        for w in s.subs {
            out.push_str(&format!(
                "complete -c kio -n '__kio_command_is {}' -a '{}'\n",
                s.name, w
            ));
        }
        for f in s.flags {
            // fish `complete` wants a long flag under `-l` (no dashes)
            // and a short flag under `-s`. The grammar's flags are all
            // long (`--check`) except `fmt`'s `-` stdin marker, which
            // is a positional sentinel, not a flag — skip it here so
            // fish doesn't render a spurious option.
            if let Some(long) = f.strip_prefix("--") {
                if *f == "--timings" {
                    out.push_str(&format!(
                        "complete -c kio -n '__kio_command_is {}' -l timings -f -a '{}'\n",
                        s.name,
                        timing_views(s.flags)
                    ));
                    continue;
                }
                if f.starts_with("--timings=") {
                    continue;
                }
                if *f == "--ignore-warning" {
                    out.push_str(&format!("complete -c kio -n '__kio_command_is {}' -l ignore-warning -r -f -a '{}'\n", s.name, warning_keywords()));
                    continue;
                }
                let argument = if s.name == "build" && matches!(*f, "--package" | "--pkg") {
                    " -r"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is {}' -l '{}'{}\n",
                    s.name, long, argument
                ));
            }
        }
        if s.name == "doc" {
            for f in grammar::DOC_FMT_FLAGS {
                let long = f.strip_prefix("--").unwrap_or(f);
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is doc fmt' -l '{long}'\n"
                ));
            }
            for f in grammar::DOC_BUILD_FLAGS {
                let long = f.strip_prefix("--").unwrap_or(f);
                let argument = if long == "format" {
                    " -r -a 'html md'"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is doc build' -l '{long}'{argument}\n"
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dependency_options_follow_the_selected_operation() {
        for cmd in grammar::COMMANDS
            .iter()
            .filter(|s| matches!(s.name, "dep" | "clean"))
        {
            for op in cmd.subs {
                let flags = operation_flags(cmd.name, op);
                if matches!(
                    (cmd.name, *op),
                    ("dep", "fetch" | "update") | ("clean", "dep")
                ) {
                    assert_eq!(flags.contains(&"--dry-run"), *op != "update");
                    assert_eq!(flags.contains(&"--allow-breaking"), *op == "update");
                    assert!(flags.contains(&"--ignore-warning"));
                }
            }
        }
    }

    #[test]
    fn check_offers_the_summary_and_both_timing_views() {
        for script in [super::render_bash(), super::render_zsh()] {
            for option in ["--timings", "--timings=modules", "--timings=macros"] {
                assert!(
                    script.split_whitespace().any(|word| word == option),
                    "{option}"
                );
            }
        }
        let fish = super::render_fish();
        assert!(fish.contains("'__kio_command_is check' -l timings -f -a 'modules macros'"));
        assert!(!fish.contains("-l 'timings="));
    }

    #[test]
    fn cache_selectors_and_limits_are_discoverable_in_each_shell() {
        for script in [
            super::render_bash(),
            super::render_zsh(),
            super::render_fish(),
        ] {
            for word in [
                "pkg/typed",
                "pkg/artifacts",
                "dep/checkout",
                "max-size",
                "max-age",
                "dry-run",
            ] {
                assert!(script.contains(word), "{word}");
            }
        }
    }
    use super::*;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn help_flag_returns_success() {
        assert_eq!(run(&argv(&["-h"])), ExitCode::Success);
        assert_eq!(run(&argv(&["--help"])), ExitCode::Success);
        // `--help` wins even when a shell is also named.
        assert_eq!(run(&argv(&["bash", "--help"])), ExitCode::Success);
    }

    #[test]
    fn missing_shell_returns_usage() {
        assert_eq!(run(&[]), ExitCode::Usage);
    }

    #[test]
    fn unknown_shell_returns_usage() {
        assert_eq!(run(&argv(&["powershell"])), ExitCode::Usage);
    }

    #[test]
    fn extra_arguments_return_usage() {
        assert_eq!(run(&argv(&["bash", "zsh"])), ExitCode::Usage);
    }

    #[test]
    fn each_shell_returns_success() {
        assert_eq!(run(&argv(&["bash"])), ExitCode::Success);
        assert_eq!(run(&argv(&["zsh"])), ExitCode::Success);
        assert_eq!(run(&argv(&["fish"])), ExitCode::Success);
    }

    /// Each rendered script is non-empty and names every advertised
    /// subcommand, so a new dispatch arm that forgets to extend the
    /// grammar is caught here rather than shipping a script that
    /// silently can't complete the new subcommand.
    #[test]
    fn scripts_name_every_subcommand() {
        let words = subcommand_words();
        for script in [render_bash(), render_zsh(), render_fish()] {
            assert!(!script.is_empty());
            for word in words.split(' ') {
                assert!(
                    script.contains(word),
                    "rendered script is missing subcommand `{word}`"
                );
            }
        }
    }

    /// The bash script wires the `complete -F _kio kio` registration
    /// and the zsh script carries the `#compdef kio` autoload header —
    /// the two load-bearing lines each shell needs to pick the script
    /// up.
    #[test]
    fn scripts_carry_registration_lines() {
        assert!(render_bash().contains("complete -F _kio kio"));
        assert!(render_zsh().starts_with("#compdef kio"));
        assert!(render_fish().contains("complete -c kio"));
    }

    #[test]
    fn named_build_completion_tracks_package_value_arity_and_end_options() {
        let build = grammar::COMMANDS
            .iter()
            .find(|s| s.name == "build")
            .unwrap();
        assert_eq!(
            build.flags,
            [
                "--package",
                "--pkg",
                "--skip-unsupported-targets",
                "--check",
                "--ignore-warning"
            ]
        );
        let bash = render_bash();
        assert!(bash.contains("--package|--pkg) operand=name ;;"));
        assert!(bash.contains("name|value) COMPREPLY=(); return 0 ;;"));
        assert!(bash.contains("--) COMPREPLY=(); return 0 ;;"));
        assert!(render_zsh().contains("_arguments -S"));
        assert!(render_zsh().contains("*--package=[select a package by name]:package name:"));
        assert!(render_zsh().contains("*:target name:'"));
        assert!(render_fish().contains("-l 'package' -r\n"));
        assert!(render_fish().contains("-l 'pkg' -r\n"));
    }
}
