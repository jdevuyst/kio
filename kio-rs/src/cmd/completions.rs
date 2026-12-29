//! Implementation of `kio completions <shell>`.
//!
//! Prints a shell completion script for `bash`, `zsh`, or `fish` to
//! stdout. The user pipes or installs the output per their shell's
//! convention (see the shell-completions guide).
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
        ("sig", "stage" | "uncommit") => &["--force", "--stdout", "--ignore-warning"],
        ("sig", "commit") => &["-m", "--message", "--stdout", "--ignore-warning"],
        ("sig", "log") => &["--breaking", "--since", "--ignore-warning"],
        ("sig", "status") => &["--ignore-warning"],
        ("clean", "doc") => &["--dry-run", "--format=html", "--format=md"],
        ("clean", "build") => &["--dry-run", "--package", "--pkg"],
        ("dep", "remap") => &["--dry-run", "--prune", "--ignore-warning"],
        ("dep", "fetch") | ("clean", "dep") => &["--dry-run", "--ignore-warning"],
        ("dep", "update") => &["--allow-breaking", "--ignore-warning"],
        _ => unreachable!("missing flags for {command} {operation}"),
    }
}

/// These options consume even a word that looks like another option.
/// A warning keyword has candidates of its own.
fn literal_options<'a>(command: &str, flags: &[&'a str]) -> Vec<&'a str> {
    let takes_value: fn(&str) -> bool = match command {
        "build" => super::build::is_value_option,
        "sig" => super::sig::is_value_option,
        "init" | "setup" => |flag| matches!(flag, "--target" | "--copyright-holder"),
        "cache" => |flag| matches!(flag, "--max-age" | "--max-size"),
        _ => unreachable!("no literal options for {command}"),
    };
    flags
        .iter()
        .copied()
        .filter(|flag| *flag != "--ignore-warning" && takes_value(flag))
        .collect()
}

/// Scan the words before the current completion prefix. Leading command
/// names do not consume an operand.
fn scan_operands(command: &str, flags: &[&str], words: &str) -> String {
    let values = literal_options(command, flags).join("|");
    // Match strip_no_cache_flags. Build and sig consume even --no-cache
    // as a literal operand. Outside an operand the case below ignores it.
    let global = if matches!(command, "build" | "sig") {
        ""
    } else {
        "                if [[ $word == --no-cache ]]; then continue; fi\n"
    };
    // COMP_WORDS can split --pkg=NAME at the equals sign.
    let inline = if command != "sig" {
        "                if [[ $operand == value && $word == \"=\" ]]; then continue; fi\n"
    } else {
        ""
    };
    let mut text = format!(
        r#"            local word operand='' operation=''
            for word in "{words}"; do
{global}{inline}                if [[ -n $operand ]]; then operand=''; continue; fi
                case $word in
                    {values}) operand=value ;;
"#
    );
    if flags.contains(&"--ignore-warning") {
        text.push_str("                    --ignore-warning) operand=warning ;;\n");
    }
    if command == "sig" {
        text.push_str(&format!(
            "                    {}) if [[ -z $operation ]]; then operation=$word; fi ;;\n",
            grammar::SIG_OPERATIONS.join("|")
        ));
    }
    if command == "build" {
        text.push_str("                    --) operand=end; break ;;\n");
    }
    text.push_str("                esac\n            done\n");
    text
}

/// An operation name may follow a package selector or a literal message.
/// Until a verb is selected the flags for all operations remain possible.
fn sig_choices(flags: &[&str]) -> String {
    let mut choices = String::from("            local choices\n            case $operation in\n");
    for op in grammar::SIG_OPERATIONS {
        choices.push_str(&format!(
            "                {op}) choices='{} -h --help' ;;\n",
            operation_flags("sig", op).join(" ")
        ));
    }
    choices.push_str(&format!(
        "                *) choices='{} {} -h --help' ;;\n            esac\n",
        grammar::SIG_OPERATIONS.join(" "),
        flags.join(" ")
    ));
    choices
}

fn timing_views(flags: &[&str]) -> String {
    flags
        .iter()
        .filter_map(|flag| flag.strip_prefix("--timings="))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Paths after the command. Numbered positions count operands only, so
/// `query --linger hover` and `query hover` both take a file next.
enum Paths {
    None,
    Many,
    One(usize),
}

fn paths(command: &str) -> Paths {
    match command {
        "check" | "test" | "repl" | "fmt" | "sig" => Paths::Many,
        "view" => Paths::One(1),
        "query" => Paths::One(2),
        // doc chooses its path slots after the operation.
        _ => Paths::None,
    }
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
    out.push_str("_kio_candidates() {\n");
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
    out.push_str("    local sub=\"\" files=\"\"\n");
    out.push_str("    local i\n");
    out.push_str("    for ((i=1; i < cword; i++)); do\n");
    out.push_str("        case \"${words[i]}\" in\n");
    out.push_str("            -*) ;;\n");
    out.push_str("            *) sub=\"${words[i]}\"; break ;;\n");
    out.push_str("        esac\n");
    out.push_str("    done\n\n");
    out.push_str("    if [ -z \"$sub\" ]; then\n");
    out.push_str(
        "        COMPREPLY=( $(compgen -W \"$subcommands -h --help -V --version --no-cache\" -- \"$cur\") )\n",
    );
    out.push_str("        return 0\n");
    out.push_str("    fi\n\n");
    out.push_str(
        "    while (( i+1 < cword )) && [[ ${words[i+1]} == --no-cache ]]; do i=$((i+1)); done\n",
    );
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
"#);
                out.push_str(&scan_operands(
                    "build",
                    operation_flags("clean", "build"),
                    "${words[@]:i+2:cword-i-2}",
                ));
                out.push_str(
                    r#"                        if [[ -n $operand ]]; then choices=''; fi ;;
                esac
"#,
                );
            }
            out.push_str("            fi\n            COMPREPLY=( $(compgen -W \"$choices\" -- \"$cur\" || true) )\n            ;;\n");
            continue;
        }
        if s.name == "cache" {
            out.push_str(&format!(
                r#"        cache)
            local choices='{} -h --help'
            if (( cword > i + 1 )); then
{}                if [[ -n $operand ]]; then COMPREPLY=(); return 0; fi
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
                scan_operands(
                    "cache",
                    &["--max-age", "--max-size"],
                    "${words[@]:i+2:cword-i-2}"
                ),
                cache_names()
            ));
            continue;
        }
        if s.name == "manual" {
            out.push_str("        manual)\n");
            out.push_str("            if (( cword == i + 1 )); then\n");
            out.push_str("                COMPREPLY=( $(compgen -W 'ls tree cat skill export -h --help' -- \"$cur\") )\n");
            out.push_str("            elif [ \"${words[i+1]}\" = export ]; then\n");
            out.push_str("                if [[ $prev = --format || ( $prev = \"=\" && ${words[cword-2]} = --format ) ]]; then\n");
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
                fmt) choices='--check -h --help'; files=yes ;;
                check) choices='-h --help'; files=yes ;;
            esac
            COMPREPLY=( $(compgen -W "$choices" -- "$cur" || true) )
            ;;
"#);
            continue;
        }
        words.push("-h".to_owned());
        words.push("--help".to_owned());
        out.push_str(&format!("        {})\n", s.name));
        if s.flags.contains(&"--linger") {
            out.push_str("            if [[ $prev == \"=\" && ${words[cword-2]} == --linger ]]; then COMPREPLY=(); return 0; fi\n");
        }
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
        if matches!(s.name, "build" | "sig" | "init" | "setup") {
            out.push_str(&scan_operands(s.name, s.flags, "${words[@]:i+1:cword-i-1}"));
            out.push_str("            case \"$operand\" in\n");
            out.push_str(&format!("                warning) COMPREPLY=( $(compgen -W '{}' -- \"$cur\" || true) ); return 0 ;;\n", warning_keywords()));
            out.push_str(
                "                end|value) COMPREPLY=(); return 0 ;;\n            esac\n",
            );
        } else if s.flags.contains(&"--ignore-warning") {
            out.push_str(&format!("            if [ \"$prev\" = --ignore-warning ]; then COMPREPLY=( $(compgen -W '{}' -- \"$cur\" || true) ); return 0; fi\n", warning_keywords()));
        }
        if s.name == "sig" {
            out.push_str(&sig_choices(s.flags));
            words = vec!["$choices".to_owned()];
        } else if matches!(s.name, "completions" | "config") {
            out.push_str("            if (( cword > i + 1 )); then COMPREPLY=( $(compgen -W '-h --help' -- \"$cur\" || true) ); return 0; fi\n");
        }
        match paths(s.name) {
            Paths::None => {}
            Paths::Many if s.name == "fmt" => out.push_str(
                r#"            files=yes
            for ((i=i+1; i < cword; i++)); do
                if [[ ${words[i]} == - ]]; then files=''; fi
            done
"#,
            ),
            Paths::Many => out.push_str("            files=yes\n"),
            Paths::One(slot) => {
                // Bash normally splits the equals sign out of --linger=5m.
                out.push_str(
                    r#"            local position=1
            for ((i=i+1; i < cword; i++)); do
                case ${words[i]} in
                    =) if [[ ${words[i-1]} == --linger ]]; then i=$((i+1)); fi ;;
                    -*) ;;
                    *) position=$((position+1)) ;;
                esac
            done
"#,
                );
                out.push_str(&format!(
                    "            if (( position == {slot} )); then files=yes; fi\n"
                ));
                out.push_str("            if [[ -z $files && $position != 1 && $cur != -* ]]; then COMPREPLY=(); return 0; fi\n");
            }
        }
        out.push_str(&format!(
            "            COMPREPLY=( $(compgen -W \"{}\" -- \"$cur\" || true) )\n",
            words.join(" ")
        ));
        out.push_str("            ;;\n");
    }
    out.push_str("        *)\n");
    out.push_str("            files=yes; COMPREPLY=()\n");
    out.push_str("            ;;\n");
    out.push_str("    esac\n");
    out.push_str(
        r#"    if [[ $files && $cur != -* ]]; then
        if [[ $sub == sig && -n ${COMPREPLY[*]-} ]]; then return 0; fi
        COMPREPLY=()
        return 1
    fi
    return 0
}

_kio() {
    # Let Readline complete only actual path operands. An empty candidate
    # keeps other slots unchanged, even when there is no matching option.
    _kio_candidates || return 0
    if (( ${#COMPREPLY[@]} == 0 )); then
        COMPREPLY=("")
        return 0
    fi
    local i
    # Readline may replace only the suffix of a single --option=value word.
    if [[ ${COMP_WORDS[COMP_CWORD]} == --*=* && ${COMP_WORDBREAKS-} == *=* ]]; then
        for i in "${!COMPREPLY[@]}"; do COMPREPLY[i]=${COMPREPLY[i]#*=}; done
    fi
    if (( ${#COMPREPLY[@]} == 1 )); then COMPREPLY[0]+=' '; fi
}
complete -o default -o nospace -F _kio kio
"#,
    );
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
    out.push_str(
        r#"    local -a prior operands
    operands=("${words[@]:1:$((CURRENT-2))}")
    prior=("${(@)words[1,CURRENT-1]:#--no-cache}")
    words=("${prior[@]}" "${words[@]:$((CURRENT-1))}")
    CURRENT=$(( ${#prior} + 1 ))
"#,
    );
    out.push_str("    local original_current=$CURRENT\n");
    out.push_str("    local -a original_words\n");
    out.push_str("    original_words=(\"${words[@]}\")\n");
    // After the command word, leave its option and operand indexes intact.
    out.push_str("    _arguments -C -A '-*' \\\n");
    out.push_str("        '-h[show help]' '--help[show help]' '-V[show version]' '--version[show version]' \\\n");
    out.push_str("        '--no-cache[disable persistent caches]' \\\n");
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
                    out.push_str(&scan_operands("build", flags, "${operands[@]}"));
                    out.push_str(
                        "                                if [[ -n $operand ]]; then return 0; fi\n",
                    );
                }
                if flags.contains(&"--ignore-warning") {
                    out.push_str(&format!("                                if [[ $operands[-1] == --ignore-warning ]]; then\n                                    _values 'warning keyword' {}\n                                    return\n                                fi\n",warning_keywords()));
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
{}                    if [[ -n $operand ]]; then return 0; fi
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
                scan_operands(
                    "cache",
                    &["--max-age", "--max-size"],
                    "${words[@]:1:$((CURRENT-2))}"
                ),
                s.subs.join(" "),
                cache_names()
            ));
            continue;
        }
        if s.name == "doc" {
            out.push_str(r#"                    local di=${original_words[(i)doc]}
                    if (( original_current == di + 1 )); then
                        compadd -- check fmt build -h --help
                    elif [[ $original_words[di+1] == build ]]; then
                        words=("${original_words[@]:$di}")
                        CURRENT=$((original_current - di))
                        _arguments '*--format=[select a documentation format]:format:(html md)' '--check[compare generated files]' '-h[show help]' '--help[show help]'
                    elif [[ $original_words[di+1] == fmt ]]; then
                        _arguments '--check[check formatting]' '-h[show help]' '--help[show help]' '*:path:_files'
                    else
                        _arguments '-h[show help]' '--help[show help]' '*:path:_files'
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
            out.push_str("                        compadd -- ls tree cat skill export -h --help\n");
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
        if matches!(s.name, "build" | "sig" | "init" | "setup") {
            out.push_str(&scan_operands(s.name, s.flags, "${operands[@]}"));
            out.push_str(&format!(
                "                    case $operand in\n                        warning) compadd -- {}; return ;;\n                        end|value) return 0 ;;\n                    esac\n",
                warning_keywords()
            ));
        } else if s.flags.contains(&"--ignore-warning") {
            out.push_str("                    if [[ $operands[-1] == --ignore-warning ]]; then\n");
            out.push_str(&format!(
                "                        _values 'warning keyword' {}\n",
                warning_keywords()
            ));
            out.push_str("                        return\n                    fi\n");
        }
        if s.name == "sig" {
            out.push_str(&sig_choices(s.flags));
            out.push_str(
                r#"                    compadd -- ${=choices}
                    if [[ $words[CURRENT] != -* ]]; then _files; fi
                    ;;
"#,
            );
            continue;
        }
        let mut flags = s.flags.join(" ");
        out.push_str(&format!(
            "                    if [[ $words[CURRENT] == -* ]]; then\n                        compadd -- {flags} -h --help\n                        return\n                    fi\n"
        ));
        if let Paths::One(slot) = paths(s.name) {
            let operation = if s.subs.is_empty() {
                String::new()
            } else {
                format!(" '1:operation:({})'", s.subs.join(" "))
            };
            if s.flags.contains(&"--linger") {
                flags.push_str(" '--linger=-[reuse analysis]:duration:()'");
            }
            out.push_str(&format!(
                "                    _arguments {flags} --no-cache{operation} '{slot}:source:_files' '{}:line and column:()'\n",
                slot + 1
            ));
        } else if matches!(paths(s.name), Paths::Many) {
            if s.name == "fmt" {
                out.push_str("                    if (( ${words[(I)-]} )); then return 0; fi\n");
            }
            out.push_str("                    _files\n");
        } else if !s.subs.is_empty() {
            out.push_str(&format!(
                "                    if (( CURRENT == 2 )); then _values '{} subcommand' {}; fi\n",
                s.name,
                s.subs.join(" ")
            ));
        } else {
            out.push_str("                    return 0\n");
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

/// `complete` normally parses a dash-prefixed value as another option.
/// These commands need to decide the slot before offering any candidates.
fn fish_value_options(out: &mut String, path: &str, flags: &[&str]) -> String {
    let command = path.rsplit(' ').next().unwrap();
    let values = literal_options(command, flags).join(" ");
    let base = format!("__kio_command_is {path}; and __kio_slot {command} {values}");
    let when = format!("{base} option");
    if command == "sig" {
        out.push_str(&format!(
            "complete -c kio -n '{when}' -a '{}'\n",
            grammar::SIG_OPERATIONS.join(" ")
        ));
        for op in grammar::SIG_OPERATIONS {
            out.push_str(&format!(
                "complete -c kio -n '{base} {op}; and string match -q -- \"-*\" (commandline -ct)' -a '{} -h --help'\n",
                operation_flags("sig",op).join(" ")
            ));
        }
    }
    out.push_str(&format!(
        "complete -c kio -n '{when}; and string match -q -- \"-*\" (commandline -ct)' -a '{} -h --help'\n",
        flags.join(" ")
    ));
    if flags.contains(&"--ignore-warning") {
        out.push_str(&format!(
            "complete -c kio -n '{base} warning' -a '{}'\n",
            warning_keywords()
        ));
    }
    format!("{base} path")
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
function __kio_slot
    set -l slot option
    set -l operation option
    for word in (commandline -opc)[2..-1]
        if test "$word" = --no-cache; and not contains -- "$argv[1]" build sig
            continue
        end
        if test $slot != option
            set slot option
        else if contains -- "$word" $argv[2..-2]
            set slot value
        else if test "$word" = --ignore-warning
            set slot warning
        else if test "$argv[1]" = sig; and test $operation = option; and contains -- "$word" @SIG_OPERATIONS@
            set operation $word
        else if test "$argv[1]" = build; and test "$word" = --
            return 1
        end
    end
    if test $slot = option
        if test "$argv[-1]" = path; return 0; end
        set slot $operation
    end
    test $slot = "$argv[-1]"
end
complete -c kio -n '__kio_command_is --' -s h -l help
complete -c kio -n '__kio_command_is --' -s V -l version
complete -c kio -n '__kio_command_is --' -l no-cache
"#.replace("@SIG_OPERATIONS@", &grammar::SIG_OPERATIONS.join(" ")).as_str(),
    );
    for s in grammar::COMMANDS {
        out.push_str(&format!(
            "complete -c kio -n '__kio_command_is --' -a '{}'\n",
            s.name
        ));
    }
    for s in grammar::COMMANDS {
        if matches!(s.name, "build" | "setup" | "init") {
            fish_value_options(&mut out, s.name, s.flags);
            continue;
        }
        if !matches!(s.name, "sig" | "cache") {
            let suffix = if s.name == "clean" {
                "; and not __kio_command_is clean build"
            } else {
                ""
            };
            out.push_str(&format!(
                "complete -c kio -n '__kio_command_is {}{suffix}' -s h -l help\n",
                s.name
            ));
        }
        if s.name == "manual" {
            out.push_str("complete -c kio -n '__kio_command_is manual; and not __fish_seen_subcommand_from ls tree cat skill export' -a 'ls tree cat skill export'\n");
            out.push_str("complete -c kio -n '__kio_command_is manual; and __fish_seen_subcommand_from export' -l format -r -f -a 'tar.gz-concat tar tar.gz'\n");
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
                if *operation == "build" {
                    fish_value_options(&mut out, "clean build", flags);
                    continue;
                }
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
                    let argument = if long == "ignore-warning" {
                        format!(" -r -f -a '{}'", warning_keywords())
                    } else {
                        String::new()
                    };
                    out.push_str(&format!("complete -c kio -n '__kio_command_is {} {operation}' -l {long}{argument}\n",s.name));
                }
            }
            continue;
        }
        if s.name == "cache" {
            let when = "__kio_command_is cache; and __kio_slot cache --max-size --max-age option";
            out.push_str(&format!("complete -c kio -n '{when}' -s h -l help\n"));
            out.push_str(&format!(
                "complete -c kio -n '__kio_command_is cache --' -a '{}'\n",
                s.subs.join(" ")
            ));
            out.push_str(&format!(
                "complete -c kio -n '{when}; and __fish_seen_subcommand_from {}' -a '{}'\n",
                s.subs.join(" "),
                cache_names()
            ));
            out.push_str(&format!(
                "complete -c kio -n '{when}; and __fish_seen_subcommand_from gc clear' -l dry-run\n"
            ));
            for flag in ["max-size", "max-age"] {
                out.push_str(&format!("complete -c kio -n '{when}; and __fish_seen_subcommand_from gc' -l {flag} -r -f\n"));
            }
            continue;
        }
        let mut when = if s.name == "sig" {
            fish_value_options(&mut out, s.name, s.flags)
        } else {
            format!("__kio_command_is {}", s.name)
        };
        let path = format!("{when}; and not string match -q -- \"-*\" (commandline -ct)");
        match paths(s.name) {
            Paths::Many => {
                let condition = if s.name == "fmt" {
                    "; and not contains -- - (commandline -opc)"
                } else {
                    ""
                };
                out.push_str(&format!("complete -c kio -n '{path}{condition}' -F\n"));
            }
            Paths::One(slot) => {
                // The executable and command precede the first operand.
                let count = "test (count (string match -rv \"^-\" -- (commandline -opc))) -eq";
                out.push_str(&format!(
                    "complete -c kio -n '{path}; and {count} {}' -F\n",
                    slot + 1
                ));
                when.push_str(&format!("; and {count} 2"));
            }
            Paths::None => {}
        }
        if s.name == "sig" {
            continue;
        }
        if matches!(s.name, "completions" | "config" | "doc") {
            when = format!("__kio_command_is {} --", s.name);
        }
        for w in s.subs {
            out.push_str(&format!("complete -c kio -n '{when}' -a '{w}'\n"));
        }
        for f in s.flags {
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
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is {}' -l '{}'\n",
                    s.name, long
                ));
            } else if *f != "-" {
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is {}' -s {}\n",
                    s.name,
                    &f[1..]
                ));
            }
        }
        if s.name == "doc" {
            for op in ["check", "fmt"] {
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is doc {op}; and not string match -q -- \"-*\" (commandline -ct)' -F\n"
                ));
            }
            for f in grammar::DOC_FMT_FLAGS {
                let long = f.strip_prefix("--").unwrap_or(f);
                out.push_str(&format!(
                    "complete -c kio -n '__kio_command_is doc fmt' -l '{long}'\n"
                ));
            }
            for f in grammar::DOC_BUILD_FLAGS {
                let long = f.strip_prefix("--").unwrap_or(f);
                let argument = if long == "format" {
                    " -r -f -a 'html md'"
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
                    ("dep", "fetch" | "remap" | "update") | ("clean", "dep")
                ) {
                    assert_eq!(flags.contains(&"--dry-run"), *op != "update");
                    assert_eq!(flags.contains(&"--prune"), *op == "remap");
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

    /// The bash script enables fallback for paths on the `_kio` registration
    /// and the zsh script carries the `#compdef kio` autoload header —
    /// the two load-bearing lines each shell needs to pick the script
    /// up.
    #[test]
    fn scripts_carry_registration_lines() {
        assert!(render_bash().contains("complete -o default -o nospace -F _kio kio"));
        assert!(render_zsh().starts_with("#compdef kio"));
        assert!(render_fish().contains("complete -c kio"));
    }

    #[test]
    fn flags_and_source_slots_are_available_in_their_command() {
        let zsh = render_zsh();
        let fish = render_fish();
        for command in grammar::COMMANDS {
            let marker = format!("                {})", command.name);
            let arm = zsh
                .lines()
                .skip_while(|line| *line != marker)
                .take_while(|line| *line != "                    ;;")
                .collect::<Vec<_>>()
                .join("\n");
            for &flag in command.flags {
                assert!(arm.contains(flag), "zsh {} {flag}", command.name);
                if flag.len() == 2 {
                    let option = &flag[1..];
                    assert!(
                        fish.lines().any(|line| {
                            line.contains(&format!("'__kio_command_is {}", command.name))
                                && (line.contains(&format!(" -s {option}"))
                                    || line
                                        .split_whitespace()
                                        .any(|word| word.trim_matches('\'') == flag))
                        }),
                        "fish {} {flag}",
                        command.name
                    );
                }
            }
            if matches!(
                command.name,
                "check" | "test" | "sig" | "doc" | "fmt" | "view" | "repl" | "query"
            ) {
                assert!(arm.contains("_files"), "zsh {}", command.name);
                assert!(
                    fish.lines().any(|line| {
                        line.contains(&format!("'__kio_command_is {}", command.name))
                            && line.ends_with(" -F")
                    }),
                    "fish {}",
                    command.name
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn bash_completes_only_path_operands() {
        let mut script = render_bash();
        script.push_str(
            r#"
set -eu
expect_kio() {
    local expected=$1
    shift
    COMP_WORDS=(kio "$@")
    COMP_CWORD=$#
    _kio
    case "$expected" in
        path) test ${#COMPREPLY[@]} -eq 0 ;;
        none) test ${#COMPREPLY[@]} -eq 1 && test -z "${COMPREPLY[0]}" ;;
        *) test ${#COMPREPLY[@]} -eq 1 && test "${COMPREPLY[0]}" = "$expected " ;;
    esac
}
expect_kio path fmt sam
expect_kio path fmt '"sample f'
expect_kio path fmt 'sample\ f'
expect_kio path --no-cache check --timings sam
expect_kio path test --ignore-warning unused-import sam
expect_kio path doc fmt --check sam
expect_kio path doc check sam
expect_kio path sig status sam
expect_kio --check fmt --ch
expect_kio -m sig commit -m
expect_kio --message sig --message stage commit --mes
expect_kio --force sig app --ignore-warning unused-import uncommit --fo
expect_kio --since sig log --sin
expect_kio none sig commit --fo
expect_kio none sig -m log commit --bre
expect_kio none sig status --stdo
expect_kio none sig status log --sin
expect_kio path sig stage --stdout sta
expect_kio none init --target --dr
expect_kio none setup --copyright-holder --def
expect_kio none cache gc pkg --max-age dep/ch
expect_kio none cache gc pkg --max-size --dry
expect_kio --max-age cache --no-cache gc pkg --max-a
expect_kio none completions bash zs
expect_kio none config path sh
expect_kio tar.gz-concat manual export --format = tar.gz-c
expect_kio --no-cache --no
expect_kio none sig commit -m sam
expect_kio path sig commit -m --ignore-warning sam
expect_kio --stdout sig commit -m --no-cache --st
expect_kio --stdout sig commit --message --no-cache --st
expect_kio --check build --pkg --no-cache --ch
expect_kio --check build --package --no-cache --ch
expect_kio --dry-run clean build --pkg --no-cache --dr
expect_kio --check build --no-cache --pkg demo --ch
expect_kio --check build --ignore-warning --no-cache --ch
expect_kio --since sig log --ignore-warning --no-cache --sin
expect_kio --deny-warnings check --ignore-warning --no-cache --den
expect_kio --include-deps test --ignore-warning --no-cache --in
expect_kio --dry-run dep fetch --ignore-warning --no-cache --dr
expect_kio --dry-run clean dep --ignore-warning --no-cache --dr
expect_kio none build --pkg --ignore-warning unused-im
expect_kio --check build --pkg -- --ch
expect_kio none build -- --ch
expect_kio none clean build -- --dry
expect_kio --dry-run clean build --pkg --package --dry
expect_kio none check --ignore-warning sam
expect_kio none check --linger = sam
expect_kio none build --pkg = --ignore-warning unused-im
expect_kio --check build --pkg = --pkg --ch
expect_kio none doc build sam
expect_kio none build --pkg sam
expect_kio none build sam
expect_kio none fmt - sam
"#,
        );
        #[cfg(feature = "repl")]
        script.push_str(
            r#"
expect_kio -P view -P
expect_kio path repl sam
expect_kio path view -P sam
expect_kio none view file.kio sam
"#,
        );
        #[cfg(feature = "lsp")]
        script.push_str(
            r#"
expect_kio hover query hov
expect_kio path query --linger hover sam
expect_kio path query --linger = 5m hover sam
expect_kio path query hover hov
expect_kio none query hover file.kio sam
"#,
        );
        let result = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-xc", &script])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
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
        for script in [render_bash(), render_zsh()] {
            assert!(script.contains("--package|--pkg) operand=value ;;"));
            assert!(script.contains("--) operand=end; break ;;"));
            assert!(script.contains("end|value)"));
        }
        let fish = render_fish();
        for command in ["build", "clean build"] {
            assert!(fish.contains(&format!(
                "__kio_command_is {command}; and __kio_slot build --package --pkg option"
            )));
        }
        assert!(fish.contains("__kio_slot sig -m --message --since option"));
        assert!(fish.contains("test \"$word\" = --"));
    }
}
