use kio_ci::{checks, exec::Tool, reports, toolchain};
use std::{env, path::Path, process};

const HELP: &str = "Usage: kio-ci exec <cargo|kio|wasm-pack> [arguments...]
       kio-ci exec package-kio package|publish [Cargo options]
       kio-ci exec -- PROGRAM [arguments...]
       kio-ci exec --toolchain=LANG,... [--environment=ID | --helpers=ID,...] -- PROGRAM [arguments...]
       kio-ci COMMAND --help

Checks and reports:
  test                   List, preview or run checks. Try kio-ci test list.
  report                 List or run longer investigations.
  watch-builds           Rebuild the compiler after each edit.
  verify-release-binary  Compare unpacked kio with the tested CI build.

Development tools:
  toolchain     Install, inspect, verify or remove tools.
  scheduler     Inspect or adjust the shared compiler queue.
  scratchpad    Locate the shared directory for local notes.
  cache         Inspect and clear runner, case and download caches.
  clean         Inspect or remove rebuildable checkout files.

Run from the checkout with the shared compiler scheduler.
Use KIO_BIN to select a Kio executable. Arguments after the tool name
are passed unchanged, including --help and --.";

fn run() -> Result<i32, String> {
    if let Some(status) = kio_ci::proxy::dispatch()? {
        return Ok(status);
    }
    let mut args = env::args_os().skip(1);
    let command = args.next().ok_or(HELP)?;
    if command == "--help" || command == "-h" {
        println!("{}", kio_ci::presentation::help(HELP));
        return Ok(0);
    }
    if command == "clean" {
        let args = args
            .map(|a| a.into_string().map_err(|_| "invalid cleanup argument"))
            .collect::<Result<Vec<_>, _>>()?;
        return kio_ci::clean::command(Path::new("."), &args);
    }
    let _worktree = if matches!(
        command.to_str(),
        Some("exec" | "test" | "report" | "watch-builds" | "verify-release-binary")
    ) {
        kio_ci::clean::reader(Path::new("."))?
    } else {
        None
    };
    if command == "verify-release-binary" {
        return kio_ci::verify_release::command(Path::new("."), &args.collect::<Vec<_>>());
    }
    if command == "report" {
        return reports::report(Path::new("."), &args.collect::<Vec<_>>());
    }
    if command == "test"
        || command == "toolchain"
        || command == "scheduler"
        || command == "scratchpad"
        || command == "cache"
        || command == "watch-builds"
    {
        let args = args
            .map(|arg| {
                arg.into_string()
                    .map_err(|a| format!("invalid {command:?} argument {a:?}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if command == "watch-builds" {
            return kio_ci::watch::run(Path::new("."), &args);
        }
        if command == "scratchpad" {
            return kio_ci::scratchpad(Path::new("."), &args);
        }
        if command == "scheduler" {
            return kio_ci::scheduler::command(Path::new("."), &args);
        }
        if command == "cache" {
            return kio_ci::cache::command(&args);
        }
        if command == "toolchain" {
            return toolchain::inspect(Path::new("."), &args);
        }
        return checks::test(Path::new("."), &args);
    }
    if command != "exec" {
        return Err(format!("unknown command {command:?}\n{HELP}"));
    }
    let mut args = args.peekable();
    if args.peek().is_some_and(|s| s == "package-kio") {
        return checks::package_kio(&args.skip(1).collect::<Vec<_>>());
    }
    let mut selection = Vec::new();
    while let Some(arg) = args.peek().and_then(|s| s.to_str()) {
        if let Some(names) = arg.strip_prefix("--toolchain=") {
            if names.is_empty() || names.starts_with('-') {
                return Err(HELP.into());
            }
            selection.push(names.to_owned());
        } else if arg.starts_with("--environment=") || arg.starts_with("--helpers=") {
            selection.push(arg.to_owned());
        } else {
            break;
        }
        args.next();
    }
    if !selection.is_empty() && !args.peek().is_some_and(|arg| arg == "--") {
        return Err(HELP.into());
    }
    let tool = match args.next().as_deref() {
        Some(name) if name == "--" => {
            Tool::Program(args.next().filter(|name| !name.is_empty()).ok_or(HELP)?)
        }
        Some(name) if name == "cargo" => Tool::Cargo,
        Some(name) if name == "wasm-pack" => Tool::WasmPack,
        Some(name) if name == "kio" => Tool::Kio,
        Some(name) if name == "--help" || name == "-h" => {
            println!("{}", kio_ci::presentation::help(HELP));
            return Ok(0);
        }
        Some(name) => return Err(format!("unknown tool {name:?}\n{HELP}")),
        None => return Err(HELP.into()),
    };
    let from = Path::new(".");
    let worker = (!selection.is_empty())
        .then(|| toolchain::verified::for_command(from, &selection))
        .transpose()
        .map_err(|message| format!("kio-ci exec: {message}"))?;
    tool.run(from, args, worker.as_ref())
}

fn main() {
    match run() {
        Ok(status) => process::exit(status),
        Err(error) => {
            kio_ci::presentation::error(&error);
            process::exit(2);
        }
    }
}
