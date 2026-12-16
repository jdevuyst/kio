//! Package creation and project integrations use the same edit plan.

mod files;
mod hooks;
mod license;
pub(super) mod options;
pub(crate) mod project;
mod starter;

use std::io::{self, IsTerminal, Write};
use std::path::Path;

use crate::diagnostic::{ColorMode, style_inline_code};
use crate::exit_code::ExitCode;
use options::{Command, Options};
use project::Project;

#[derive(Debug)]
struct Error {
    code: ExitCode,
    message: String,
}

impl Error {
    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: ExitCode::Usage,
            message: message.into(),
        }
    }

    fn io(message: impl Into<String>) -> Self {
        Self {
            code: ExitCode::Internal,
            message: message.into(),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::io(error.to_string())
    }
}

type Result<T> = std::result::Result<T, Error>;

pub fn run(args: &[String]) -> ExitCode {
    dispatch(Command::Init, args)
}

pub(crate) fn setup(args: &[String]) -> ExitCode {
    #[cfg(feature = "surface")]
    if let [flag, prefix] = args
        && let Some(checks) = flag.strip_prefix("--run-git-hooks=")
    {
        return hooks::run(checks, prefix);
    }
    dispatch(Command::Setup, args)
}

fn dispatch(command: Command, args: &[String]) -> ExitCode {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        crate::help::print(&command.help(), false);
        return ExitCode::Success;
    }
    match execute(command, args) {
        Ok(()) => ExitCode::Success,
        Err(error) => {
            eprintln!("error: {}", error.message);
            error.code
        }
    }
}

fn execute(command: Command, args: &[String]) -> Result<()> {
    let mut options = Options::parse(command, args)?;
    if matches!(options.license, Some(license::Choice::List)) {
        return license::list(options.dry_run);
    }
    let root = std::env::current_dir()?;
    let project = Project::inspect(&root, command)?;
    if command == Command::Setup && args.is_empty() {
        project.status(&root);
        return Ok(());
    }
    if options.interactive {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() || !io::stderr().is_terminal()
        {
            return Err(Error::usage(
                "interactive setup needs a terminal. Use explicit options in a script.",
            ));
        }
        options.guide(&root, &project)?;
    }
    if options.license.is_some() && project.license_present {
        return Err(Error::usage(
            "an existing license was found. No files changed.",
        ));
    }
    let mut plan = project.plan(&root, options.resolve(&root)?)?;
    if let Some(choice) = &options.license {
        plan.with_license(license::select(
            choice,
            options.holder.as_deref(),
            options.interactive,
            options.dry_run,
        )?);
    }
    if options.dry_run {
        plan.show("Preview", false);
        return Ok(());
    }
    if options.interactive {
        plan.show("Review changes", false);
        if plan.is_empty() {
            return Ok(());
        }
        io::stdout().flush()?;
        if !confirm("Apply these changes?", false)? {
            println!("Cancelled. No project files changed.");
            return Ok(());
        }
    }
    plan.apply(&root)?;
    if !options.interactive {
        plan.show(
            if command == Command::Init {
                "Package created"
            } else {
                "Project setup"
            },
            true,
        );
    } else {
        println!("Done.");
    }
    if command == Command::Init {
        println!();
        plan.host_hints();
        hint("Run `kio setup` to see what’s installed, or `kio setup -i` to make changes.");
    }
    Ok(())
}

fn hint(text: &str) {
    println!("{}", style_inline_code(text, ColorMode::for_stdout()));
}

fn row(label: &str, name: &str) {
    let label = format!("{label:<9}");
    if ColorMode::for_stdout() == ColorMode::Always {
        let color = match label.trim() {
            "Add" | "Added" => 32,
            "Remove" | "Removed" | "Review" => 33,
            _ => 36,
        };
        println!("  \x1b[1;{color}m{label}\x1b[0m{name}");
    } else {
        println!("  {label}{name}");
    }
}

fn ask(label: &str, default: &str) -> Result<String> {
    if default.is_empty() {
        eprint!("{label}> ");
    } else {
        eprint!("{label} [{}] ", default.escape_debug());
    }
    io::stderr().flush()?;
    let mut text = String::new();
    if io::stdin().read_line(&mut text)? == 0 {
        return Err(Error::usage("input closed. No project files changed."));
    }
    let answer = text.trim();
    Ok(if answer.is_empty() { default } else { answer }.to_owned())
}

fn confirm(label: &str, default: bool) -> Result<bool> {
    loop {
        let answer = ask(label, if default { "Y/n" } else { "y/N" })?;
        match answer.to_ascii_lowercase().as_str() {
            "yes" | "y" => return Ok(true),
            "no" | "n" => return Ok(false),
            "y/n" => return Ok(default),
            _ => eprintln!("Please enter y or n."),
        }
    }
}

fn default_name(root: &Path) -> Result<&str> {
    root.file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| Error::usage("cannot infer package name from the current directory"))
}

fn validate_package_name(name: &str) -> Result<()> {
    let role = crate::naming::NameRole::Package;
    crate::naming::validate_user_name(name, role).map_err(|violation| {
        Error::usage(format!(
            "invalid package name `{}`: {}",
            name.escape_debug(),
            violation.explanation(role)
        ))
    })
}
