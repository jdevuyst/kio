//! Only a named cleanup operation can remove files.
use crate::ExitCode;

const HELP: &str = "Usage: kio clean <subcommand>

Preview an operation with --dry-run before removing files.

Subcommands:
  dep [NAME...]    Remove materialized dependencies from this package.

Use `kio cache clear` to remove cached data.";

pub(crate) fn run(args: &[String], prime_only: bool) -> ExitCode {
    match args.split_first() {
        None => {}
        Some((verb, rest)) => match verb.as_str() {
            "dep" => return super::dep::run_clean(prime_only, rest),
            "-h" | "--help" => {}
            _ => {
                eprintln!("error: unknown cleanup operation `{}`", verb.escape_debug());
                eprintln!(
                    "{}",
                    crate::help::render(
                        HELP,
                        prime_only,
                        crate::diagnostic::ColorMode::for_stderr()
                    )
                );
                return ExitCode::Usage;
            }
        },
    }
    crate::help::print(HELP, prime_only);
    ExitCode::Success
}
