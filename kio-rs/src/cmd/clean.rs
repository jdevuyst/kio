//! Only a named cleanup operation can remove files.
use crate::ExitCode;

const HELP: &str = "Usage: kio clean <subcommand>

Preview an operation with --dry-run before removing files.

Subcommands:
  build [TARGET...]  Remove generated code for the selected targets.
  dep [NAME...]      Remove materialized dependencies from this package.{doc}

Use `kio cache clear` to remove cached data.

Exit codes (per {base}/specs/exit-codes.md): 0 for help and 2 for an
unknown operation. Each operation documents its own errors.

See {base}/specs/cli.md#kio-clean for full command behavior.";

pub(crate) fn run(args: &[String], prime_only: bool) -> ExitCode {
    let doc = if prime_only {
        ""
    } else {
        "\n  doc                Remove generated documentation. Select with --format=html or --format=md."
    };
    let help = HELP.replace("{doc}", doc);
    match args.split_first() {
        None => {}
        Some((verb, rest)) => match verb.as_str() {
            "build" => return super::build::run_clean(rest, prime_only),
            #[cfg(feature = "surface")]
            "doc" if !prime_only => return crate::kiodoc::run_clean(rest),
            "dep" => return super::dep::run_clean(prime_only, rest),
            "-h" | "--help" => {}
            _ => {
                eprintln!("error: unknown cleanup operation `{}`", verb.escape_debug());
                eprintln!(
                    "{}",
                    crate::help::render(
                        &help,
                        prime_only,
                        crate::diagnostic::ColorMode::for_stderr()
                    )
                );
                return ExitCode::Usage;
            }
        },
    }
    crate::help::print(&help, prime_only);
    ExitCode::Success
}
