//! Retain explicit choices until after prompting. Resolve defaults once,
//! before handing any work to the project planner.

use std::path::Path;

use super::license::Choice;
use super::project::{Git, Integration, Project, State};
use super::{Error, Result, ask, confirm, default_name, validate_package_name};
use crate::build_target::BuildTarget;

macro_rules! project_flags {
    ($($name:literal),*) => {
        pub(in crate::cmd) const INIT_FLAGS: &[&str] = &[$($name,)* "--target", "--no-targets", "--no-readme", "--starter-deps"];
        pub(in crate::cmd) const SETUP_FLAGS: &[&str] = &[$($name,)* "--defaults", "--remove"];
    }
}
project_flags!(
    "-i",
    "--interactive",
    "--dry-run",
    "--git",
    "--no-git",
    "--skill",
    "--no-skill",
    "--agents-md",
    "--git-hooks",
    "--license",
    "--copyright-holder"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Init,
    Setup,
}

impl Command {
    pub fn help(self) -> String {
        let (intro, anchor) = match self {
            Self::Init => (
                "Usage: kio init [<package-name>] [options]

Create a package in the current directory. The directory name supplies
the default package name. Kio creates <package-name>.pkg.kio and src/main.kio.
Kio adds README.md unless the directory already has a README.
An existing package or src/main.kio is left untouched.

Examples:
  kio init                          Start with JavaScript in out/js/
  kio init hello --target rust      Use Rust instead
  kio init -i                       Choose a name, targets and integrations
  kio setup --remove --skill        Remove the installed skill later
  kio setup --remove --git-hooks    Uninstall Kio’s pre-commit checks

Package options:
  --target <name>   Select a target. Repeat to select several.
  --no-targets      Leave the build cache enabled without generating code.
  --no-readme       Skip the package README.
  --starter-deps    Fetch the macros library for this Kio release using Git.",
                "kio-init-package-name",
            ),
            Self::Setup => (
                "Usage: kio setup [options]

Connect this project to other tools. With no options, show the current
settings and the effect of applying the defaults. No files are changed.

Examples:
  kio setup -i                        Review, add or remove integrations
  kio setup --defaults --dry-run      Preview the same defaults as init
  kio setup --skill --agents-md       Install both agent integrations
  kio setup --remove --agents-md      Remove only Kio's instructions
  kio setup --git-hooks=fmt,test      Check staged formatting and tests
  kio setup --remove --git-hooks=test Keep other pre-commit checks

Setup options:
  --defaults        Apply the defaults used by kio init.
  --remove          Remove the selected Kio integrations. Git and LICENSE stay.",
                "kio-setup",
            ),
        };
        format!(
            "{intro}

Defaults for kio init and kio setup --defaults:
  Initialize Git if available and outside an existing repository.
  Install the Kio skill in .agents/skills/kio/SKILL.md.

Integration options:
  --git             Initialize Git if needed. Require Git to be installed.
  --no-git          Skip Git initialization.
  --skill           Install the skill printed by `kio manual skill`.
  --no-skill        Skip skill installation.
  --agents-md       Add a Kio section to AGENTS.md.
  --git-hooks       Check staged Kio formatting before commit.
  --git-hooks=LIST  Add comma-separated checks. Keep existing Kio checks.

Pre-commit checks:
  fmt, doc-fmt        Check staged Kio or documentation formatting.
  check, test, sig    Check the package, run tests or check signatures.
  git-artifacts       Verify generated code and docs under staged Git rules.
  build               Verify all generated targets, including ignored files.
  doc-check           Validate documentation.
  doc-build-html, doc-build-md
                      Verify the selected site, including ignored files.

Use `kio setup --remove --git-hooks` for all Kio checks or specify a list.
Existing custom hooks are left alone.

License options:
  --license          List the available licenses. No project changes.
  --license=<ID>     Create LICENSE using a template from GitHub.
  --copyright-holder <name>
                     Supply the holder when the template needs one.

Run `kio setup -i --license` to choose a license. The first request needs
Git and a network connection. Cached licenses work offline.

Options:
  -i, --interactive   Ask for choices, then confirm before writing.
  --dry-run           Show the planned changes without applying them.
  -h, --help          Show this help and exit.

Exit codes (per {{base}}/specs/exit-codes.md): 0 on success, 2 on usage
errors or conflicts, 1 on filesystem or tool errors.

See {{base}}/specs/cli.md#{anchor} for full command behavior."
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Action {
    #[default]
    Keep,
    Default,
    Install,
    Remove,
}

#[derive(Debug)]
pub(super) struct Package {
    pub name: String,
    pub targets: Vec<BuildTarget>,
    pub readme: bool,
    pub starter_deps: Option<super::starter::Cache>,
}

#[derive(Debug, Default)]
pub(super) struct Request {
    pub package: Option<Package>,
    pub git: Action,
    pub skill: Action,
    pub agents: Action,
    pub hooks: Option<super::hooks::Change>,
    pub remove: bool,
}

#[derive(Debug)]
pub(super) struct Options {
    command: Command,
    name: Option<String>,
    targets: Option<Vec<BuildTarget>>,
    readme: bool,
    starter_deps: bool,
    defaults: bool,
    remove: bool,
    git: Option<Action>,
    skill: Option<Action>,
    agents: Option<Action>,
    hooks: Option<super::hooks::Change>,
    pub license: Option<Choice>,
    pub holder: Option<String>,
    pub interactive: bool,
    pub dry_run: bool,
}

fn set(slot: &mut Option<Action>, value: bool, flag: &str) -> Result<()> {
    let value = if value { Action::Install } else { Action::Keep };
    if slot.is_some_and(|old| old != value) {
        return Err(Error::usage(format!("conflicting options for {flag}")));
    }
    *slot = Some(value);
    Ok(())
}

fn target(name: &str) -> Result<BuildTarget> {
    BuildTarget::from_id(name).ok_or_else(|| {
        Error::usage(format!(
            "unknown target `{}`. Choose from {}.",
            name.escape_debug(),
            target_names()
        ))
    })
}

fn target_names() -> String {
    BuildTarget::ALL
        .iter()
        .map(|target| target.id())
        .collect::<Vec<_>>()
        .join(", ")
}

impl Options {
    pub fn parse(command: Command, args: &[String]) -> Result<Self> {
        let init = command == Command::Init;
        let mut opts = Self {
            command,
            name: None,
            targets: None,
            readme: init,
            starter_deps: false,
            defaults: init,
            remove: false,
            git: None,
            skill: None,
            agents: None,
            hooks: None,
            license: None,
            holder: None,
            interactive: false,
            dry_run: false,
        };
        let only_list = args.iter().all(|a| a == "--license" || a == "--dry-run");
        let mut args = args.iter().map(String::as_str);
        let mut no_targets = false;
        while let Some(arg) = args.next() {
            match arg {
                "-i" | "--interactive" => opts.interactive = true,
                "--dry-run" => opts.dry_run = true,
                "--defaults" if !init => opts.defaults = true,
                "--remove" if !init => opts.remove = true,
                "--git" | "--no-git" => set(&mut opts.git, arg == "--git", "--git")?,
                "--skill" | "--no-skill" => set(&mut opts.skill, arg == "--skill", "--skill")?,
                "--agents-md" => opts.agents = Some(Action::Install),
                _ if arg == "--git-hooks" || arg.starts_with("--git-hooks=") => {
                    if opts
                        .hooks
                        .replace(super::hooks::Change::parse(arg)?)
                        .is_some()
                    {
                        return Err(Error::usage(
                            "use one --git-hooks option with a comma-separated list",
                        ));
                    }
                }
                _ if arg == "--license" || arg.starts_with("--license=") => {
                    if opts.license.is_some() {
                        return Err(Error::usage("choose one license"));
                    }
                    opts.license = Some(match arg.strip_prefix("--license=") {
                        None => Choice::List,
                        Some("") => {
                            return Err(Error::usage(
                                "supply a license ID, or run `kio setup -i --license`",
                            ));
                        }
                        Some(id) => Choice::Id(id.into()),
                    });
                }
                _ if arg == "--copyright-holder" || arg.starts_with("--copyright-holder=") => {
                    let value = arg
                        .strip_prefix("--copyright-holder=")
                        .or_else(|| args.next())
                        .filter(|s| !s.is_empty() && !s.starts_with('-'))
                        .ok_or_else(|| Error::usage("--copyright-holder needs a name"))?;
                    if opts.holder.replace(value.to_owned()).is_some() {
                        return Err(Error::usage("supply one copyright holder"));
                    }
                }
                "--no-targets" if init => no_targets = true,
                "--no-readme" if init => opts.readme = false,
                "--starter-deps" if init => opts.starter_deps = true,
                _ if init && (arg == "--target" || arg.starts_with("--target=")) => {
                    let name = arg
                        .strip_prefix("--target=")
                        .or_else(|| args.next())
                        .ok_or_else(|| Error::usage("--target needs a target name"))?;
                    let t = target(name)?;
                    let targets = opts.targets.get_or_insert_default();
                    if !targets.contains(&t) {
                        targets.push(t);
                    }
                }
                _ if init && !arg.starts_with('-') && opts.name.is_none() => {
                    validate_package_name(arg)?;
                    opts.name = Some(arg.to_owned());
                }
                _ => {
                    return Err(Error::usage(format!(
                        "unexpected argument `{}`",
                        arg.escape_debug()
                    )));
                }
            }
        }
        if no_targets {
            if opts.targets.is_some() {
                return Err(Error::usage("--target conflicts with --no-targets"));
            }
            opts.targets = Some(Vec::new());
        }
        if matches!(opts.license, Some(Choice::List)) {
            if opts.interactive {
                opts.license = Some(Choice::Pick);
            } else if !only_list {
                return Err(Error::usage(
                    "use --license=<ID> or choose a license with `kio setup -i --license`",
                ));
            }
        }
        if opts.holder.is_some() && opts.license.is_none() {
            return Err(Error::usage(
                "--copyright-holder requires --license=<ID> or -i --license",
            ));
        }
        if opts.remove
            && (opts.git.is_some()
                || opts.license.is_some()
                || opts.defaults
                || opts.skill == Some(Action::Keep)
                || opts.skill.is_none() && opts.agents.is_none() && opts.hooks.is_none())
        {
            return Err(Error::usage(
                "use --remove with --skill, --agents-md or --git-hooks, without defaults or Git initialization",
            ));
        }
        Ok(opts)
    }

    pub fn guide(&mut self, root: &Path, project: &Project) -> Result<()> {
        if self.remove || (self.command == Command::Setup && self.license.is_some()) {
            return Ok(());
        }
        if self.command == Command::Init {
            if self.name.is_none() {
                loop {
                    let name = ask("Package name", default_name(root).unwrap_or(""))?;
                    match validate_package_name(&name) {
                        Ok(()) => {
                            self.name = Some(name);
                            break;
                        }
                        Err(error) => eprintln!("{}", error.message),
                    }
                }
            }
            if self.targets.is_none() {
                eprintln!(
                    "Targets: {}. Enter a comma-separated list or none.",
                    target_names()
                );
                loop {
                    let names = ask("Build targets", "js")?;
                    if names == "none" {
                        self.targets = Some(Vec::new());
                        break;
                    }
                    match names
                        .split(',')
                        .map(|s| target(s.trim()))
                        .collect::<Result<Vec<_>>>()
                    {
                        Ok(targets) => {
                            let mut unique = Vec::new();
                            for t in targets {
                                if !unique.contains(&t) {
                                    unique.push(t);
                                }
                            }
                            self.targets = Some(unique);
                            break;
                        }
                        Err(error) => eprintln!("{}", error.message),
                    }
                }
            }
            if self.readme && !project.readme_present {
                self.readme = confirm("Create README.md?", true)?;
            }
            if !self.starter_deps {
                self.starter_deps =
                    confirm("Fetch the macros library with Git (--starter-deps)?", false)?;
            }
        }
        if self.git.is_none() && project.git == Git::Available {
            let selected = confirm("Initialize Git?", self.defaults)?;
            self.git = Some(if selected {
                Action::Install
            } else {
                Action::Keep
            });
        }
        for (choice, item, label, default) in [
            (&mut self.skill, &project.skill, "Kio skill", self.defaults),
            (
                &mut self.agents,
                &project.agents,
                "Kio section in AGENTS.md",
                false,
            ),
        ] {
            if choice.is_none() {
                *choice = guided_choice(self.command, item, label, default)?;
            }
        }
        if self.hooks.is_none()
            && (project.git == Git::Existing || self.git == Some(Action::Install))
        {
            self.hooks = project.hooks.guide()?;
        }
        if self.license.is_none()
            && !project.license_present
            && confirm("Choose a license from GitHub?", false)?
        {
            self.license = Some(Choice::Pick);
        }
        Ok(())
    }

    pub fn resolve(&self, root: &Path) -> Result<Request> {
        let package = if self.command == Command::Init {
            let name = match &self.name {
                Some(name) => name.clone(),
                None => default_name(root)?.to_owned(),
            };
            validate_package_name(&name)?;
            Some(Package {
                name,
                readme: self.readme,
                starter_deps: self
                    .starter_deps
                    .then_some(if self.dry_run || self.interactive {
                        super::starter::Cache::Private
                    } else {
                        super::starter::Cache::Shared
                    }),
                targets: self
                    .targets
                    .clone()
                    .unwrap_or_else(|| vec![BuildTarget::Js]),
            })
        } else {
            None
        };
        let choice = |enabled: Option<Action>, default| match enabled {
            Some(Action::Install) if self.remove => Action::Remove,
            Some(action) => action,
            None if default => Action::Default,
            None => Action::Keep,
        };
        Ok(Request {
            package,
            git: choice(self.git, self.defaults),
            skill: choice(self.skill, self.defaults),
            agents: choice(self.agents, false),
            hooks: self.hooks.clone(),
            remove: self.remove,
        })
    }
}

fn guided_choice(
    command: Command,
    item: &Integration,
    label: &str,
    default: bool,
) -> Result<Option<Action>> {
    match item.state {
        State::Managed if command == Command::Setup => {
            Ok(Some(if confirm(&format!("Keep {label}?"), true)? {
                Action::Keep
            } else {
                Action::Remove
            }))
        }
        State::Missing => Ok(Some(if confirm(&format!("Install {label}?"), default)? {
            Action::Install
        } else {
            Action::Keep
        })),
        _ => Ok(None),
    }
}
