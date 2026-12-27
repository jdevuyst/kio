//! Discover project state once. Only exact Kio-managed content can be removed.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command as Process, Stdio};

use super::files::{self, Edit};
use super::options::{Action, Command, Package, Request};
use super::{Error, Result, hint, row};
use crate::path_display::report_path;

const SKILL_PATH: &str = ".agents/skills/kio/SKILL.md";
const SKILL: &str = include_str!("../../kio-skill.md");
const AGENTS: &str = "AGENTS.md";
const START: &str = "<!-- kio:begin -->";
const END: &str = "<!-- kio:end -->";

fn section() -> String {
    format!(
        "{START}\n## Kio\n\nFor Kio code, read the guide bundled with the project's compiler using\n`kio manual cat KIO-FOR-AGENTS.md`.\n{END}\n"
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Missing,
    Managed,
    Custom,
    Review,
}

pub(super) struct Integration {
    path: &'static str,
    pub state: State,
    change: Option<Edit>,
    reason: Option<String>,
}

impl Integration {
    fn inspect(root: &Path, path: &'static str) -> Self {
        let read = files::read(root, Path::new(path));
        match read {
            Ok(content) => Self::classify(path, content),
            Err(error) => Self {
                path,
                state: State::Review,
                change: None,
                reason: Some(error.to_string()),
            },
        }
    }

    fn classify(path: &'static str, before: Option<Vec<u8>>) -> Self {
        let bytes = before.as_deref().unwrap_or_default();
        let (state, after) = if path == SKILL_PATH {
            match &before {
                None => (State::Missing, Some(SKILL.as_bytes().to_vec())),
                Some(_) if bytes == SKILL.as_bytes() => (State::Managed, None),
                _ => (State::Review, None),
            }
        } else if let Ok(text) = std::str::from_utf8(bytes) {
            let block = section();
            if text.contains(START) || text.contains(END) {
                if text.matches(START).count() == 1
                    && text.matches(END).count() == 1
                    && let Some((prefix, suffix)) = text.split_once(&block)
                    && (prefix.is_empty() || prefix.ends_with('\n'))
                {
                    // Setup adds one separator. Keep it if removing the
                    // section would join two lines written by the user.
                    let prefix = prefix
                        .strip_suffix('\n')
                        .filter(|p| {
                            p.is_empty()
                                || p.ends_with('\n')
                                || suffix.is_empty()
                                || suffix.starts_with(['\n', '\r'])
                        })
                        .unwrap_or(prefix);
                    (
                        State::Managed,
                        Some(format!("{prefix}{suffix}").into_bytes()),
                    )
                } else {
                    (State::Review, None)
                }
            } else if text.contains("kio manual cat KIO-FOR-AGENTS.md") {
                (State::Custom, None)
            } else {
                let separator = if text.is_empty() { "" } else { "\n" };
                (
                    State::Missing,
                    Some(format!("{text}{separator}{block}").into_bytes()),
                )
            }
        } else {
            (State::Review, None)
        };
        let change = matches!(state, State::Missing | State::Managed).then(|| Edit {
            path: path.into(),
            before,
            after,
            remove: state == State::Managed,
        });
        Self {
            path,
            state,
            change,
            reason: None,
        }
    }

    fn label(&self) -> &'static str {
        if self.path == SKILL_PATH {
            "the Kio skill"
        } else {
            "the Kio section in AGENTS.md"
        }
    }

    fn description(&self) -> String {
        let detail = match self.state {
            State::Missing => "not installed",
            State::Managed => "installed",
            State::Custom => "existing instructions",
            State::Review => self
                .reason
                .as_deref()
                .unwrap_or("existing content differs from Kio's template"),
        };
        format!("{} ({detail})", self.path)
    }

    fn plan(self, action: Action, plan: &mut Plan) -> Result<()> {
        match (self.state, action) {
            (State::Missing, Action::Install | Action::Default)
            | (State::Managed, Action::Remove) => {
                plan.edits
                    .push(self.change.expect("a managed transition has a file edit"));
            }
            (State::Review, Action::Install | Action::Remove) | (State::Custom, Action::Remove) => {
                return Err(Error::usage(format!(
                    "review {}. No changes made.",
                    self.description()
                )));
            }
            (State::Review, _) => plan.notes.push(("Review", self.description())),
            (State::Missing, Action::Keep) => {}
            _ => plan.notes.push(("Keep", self.description())),
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Git {
    Unavailable,
    Available,
    Existing,
    Blocked,
}

pub(crate) fn git(root: &Path) -> Process {
    let mut command = Process::new("git");
    command.current_dir(root).stdin(Stdio::null());
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_TEMPLATE_DIR",
    ] {
        command.env_remove(key);
    }
    command
}

impl Git {
    fn inspect(root: &Path) -> Result<Self> {
        let output = match git(root)
            .args(["rev-parse", "--is-inside-work-tree"])
            .output()
        {
            Ok(output) => output,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::Unavailable),
            Err(err) => return Err(err.into()),
        };
        if output.status.success() {
            return Ok(if output.stdout.starts_with(b"true") {
                Self::Existing
            } else {
                Self::Blocked
            });
        }
        for ancestor in root.ancestors() {
            match ancestor.join(".git").symlink_metadata() {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Ok(Self::Blocked),
            }
        }
        Ok(Self::Available)
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Existing => "Git repository already in use",
            Self::Available => "Git repository",
            Self::Unavailable => "Git is unavailable",
            Self::Blocked => "Cannot verify the enclosing Git repository",
        }
    }
}

pub(super) struct Project {
    pub git: Git,
    pub hooks: super::hooks::Hook,
    pub license_present: bool,
    pub readme_present: bool,
    pub skill: Integration,
    pub agents: Integration,
}

/// Check for package conflicts and report whether a README already exists.
fn inspect_destinations(root: &Path) -> Result<bool> {
    let mut readme_present = false;
    let mut conflicts = Vec::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        readme_present |= entry
            .file_name()
            .to_string_lossy()
            .split('.')
            .next()
            .is_some_and(|stem| stem.eq_ignore_ascii_case("README"));
        let path = entry.path();
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(crate::file_kind::is_package_file)
        {
            conflicts.push(path);
        }
    }
    let entry = root.join("src/main.kio");
    crate::path_comparison::check_output_entry(root, &entry, &mut Default::default())
        .map_err(|e| Error::usage(e.to_string()))?;
    if entry.is_symlink() || entry.try_exists()? {
        conflicts.push(entry);
    }
    conflicts.sort();
    if let Some(path) = conflicts.first() {
        return Err(Error::usage(format!(
            "refusing to overwrite existing package file {}. Run `kio setup` to review integrations.",
            report_path(path)
        )));
    }
    Ok(readme_present)
}

impl Project {
    pub fn inspect(root: &Path, command: Command) -> Result<Self> {
        let readme_present = command == Command::Init && inspect_destinations(root)?;
        let git = Git::inspect(root)?;
        Ok(Self {
            git,
            hooks: super::hooks::Hook::inspect(root, git)
                .unwrap_or_else(|e| super::hooks::Hook::Custom(e.message)),
            readme_present,
            license_present: super::license::present(root)?,
            skill: Integration::inspect(root, SKILL_PATH),
            agents: Integration::inspect(root, AGENTS),
        })
    }

    pub fn status(&self, root: &Path) {
        println!("Project integrations  {}", report_path(root));
        row(
            match self.git {
                Git::Existing => "Keep",
                Git::Available => "Add",
                Git::Unavailable => "Skip",
                Git::Blocked => "Review",
            },
            self.git.describe(),
        );
        for item in [&self.skill, &self.agents] {
            let label = match item.state {
                State::Missing if item.path == SKILL_PATH => "Add",
                State::Missing => "Optional",
                State::Managed | State::Custom => "Keep",
                State::Review => "Review",
            };
            row(label, &item.description());
        }
        self.hooks.status();
        if self.license_present {
            row("Keep", "Existing license file");
        } else {
            row("Optional", "LICENSE");
            hint("Choose a license with `kio setup -i --license`.");
        }
        println!();
        if self.git == Git::Available || self.skill.state == State::Missing {
            hint("Preview the items marked Add with `kio setup --defaults --dry-run`.");
        }
        hint("Run `kio setup -i` to make changes.");
        for (item, flag) in [(&self.skill, "--skill"), (&self.agents, "--agents-md")] {
            match item.state {
                State::Missing => hint(&format!(
                    "Install {} with `kio setup {flag}`.",
                    item.label()
                )),
                State::Managed => hint(&format!(
                    "Remove {} with `kio setup --remove {flag}`.",
                    item.label()
                )),
                _ => {}
            }
        }
    }

    pub fn plan(self, root: &Path, request: Request) -> Result<Plan> {
        let mut plan = Plan::default();
        if let Some(package) = request.package {
            let path = format!("{}.pkg.kio", package.name);
            for name in [path.as_str(), "src/main.kio"] {
                if files::read(root, Path::new(name))?.is_some() {
                    return Err(Error::usage(format!("{name} already exists")));
                }
            }
            plan.edits.push(Edit::new(path, package_source(&package)));
            plan.edits.push(Edit::new("src/main.kio", main_source()));
            if package.readme {
                if self.readme_present {
                    plan.notes.push(("Keep", "Existing README".into()));
                } else {
                    let text = format!(include_str!("package-readme.md"), package = package.name);
                    plan.edits.push(Edit::new("README.md", text));
                }
            }
            plan.package = Some(package);
        }
        match (self.git, request.git) {
            (Git::Existing, _) => plan.notes.push(("Keep", self.git.describe().into())),
            (_, Action::Keep) => {}
            (Git::Available, _) => plan.init_git = true,
            (_, Action::Default) => plan.notes.push(("Skip", self.git.describe().into())),
            _ => return Err(Error::usage(self.git.describe())),
        }
        if let Some(change) = request.hooks {
            plan.hooks = self.hooks.plan(
                &change,
                request.remove,
                self.git == Git::Existing || plan.init_git,
                &mut plan.notes,
            )?;
        }
        self.skill.plan(request.skill, &mut plan)?;
        self.agents.plan(request.agents, &mut plan)?;
        if let Some(package) = &plan.package
            && let Some(cache) = package.starter_deps
        {
            super::starter::check_destinations(root)?;
            let edits = super::super::progress::during("Fetching the macros library", || {
                super::starter::fetch(package, cache)
            })?;
            plan.edits.extend(edits);
        }
        Ok(plan)
    }
}

#[derive(Default)]
pub(super) struct Plan {
    package: Option<Package>,
    init_git: bool,
    hooks: Option<super::hooks::Edit>,
    license: Option<(String, String)>,
    edits: Vec<Edit>,
    notes: Vec<(&'static str, String)>,
}

impl Plan {
    pub fn with_license(&mut self, license: super::license::License) {
        self.license = Some((license.source, license.refresh));
        self.edits.push(license.edit);
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && !self.init_git && self.hooks.is_none()
    }

    pub fn host_hints(&self) {
        if let Some(package) = &self.package {
            for target in &package.targets {
                if target.id() != "kio-prime" {
                    hint(&format!(
                        "See the {} host guide with `kio manual cat docs/hosts/{}.md`.",
                        target.id(),
                        target.id()
                    ));
                }
            }
        }
    }

    pub fn show(&self, title: &str, applied: bool) {
        let verb = |action| match (applied, action) {
            (true, "Add") => "Added",
            (true, "Remove") => "Removed",
            (true, "Keep") => "Kept",
            (true, "Skip") => "Skipped",
            _ => action,
        };
        if let Some(pkg) = &self.package {
            println!("{title}  {}", pkg.name);
            let targets = pkg
                .targets
                .iter()
                .map(|target| target.id())
                .collect::<Vec<_>>();
            row(
                "Targets",
                if targets.is_empty() {
                    "none".into()
                } else {
                    targets.join(", ")
                }
                .as_str(),
            );
        } else {
            println!("{title}");
        }
        for edit in &self.edits {
            let label = if edit.path == Path::new(AGENTS) {
                "Kio section in AGENTS.md".to_owned()
            } else {
                report_path(&edit.path)
            };
            row(verb(if edit.remove { "Remove" } else { "Add" }), &label);
        }
        if self.init_git {
            row(verb("Add"), "Git repository");
        }
        for (label, detail) in &self.notes {
            row(verb(label), detail);
        }
        if let Some((source, refresh)) = &self.license {
            row("Source", source);
            if !refresh.is_empty() {
                hint(refresh);
            }
        }
        if self.is_empty() {
            println!("No changes needed.");
        }
    }

    pub fn apply(&self, root: &Path) -> Result<()> {
        if self.package.is_some()
            && inspect_destinations(root)?
            && self
                .edits
                .iter()
                .any(|edit| edit.path == Path::new("README.md"))
        {
            return Err(Error::usage(
                "a README appeared after initialization was planned",
            ));
        }
        if self
            .package
            .as_ref()
            .is_some_and(|p| p.starter_deps.is_some())
        {
            super::starter::check_destinations(root)?;
        }
        if self.license.is_some() && super::license::present(root)? {
            return Err(Error::usage("a license appeared after setup was planned"));
        }
        files::apply(root, &self.edits, || {
            if self.init_git {
                if Git::inspect(root)? != Git::Available {
                    return Err(Error::usage("Git settings changed after setup was planned"));
                }
                let output = git(root).args(["init", "--quiet"]).output()?;
                if !output.status.success() {
                    return Err(Error::io(format!(
                        "Git initialization failed. Check .git for partial changes.\n{}",
                        String::from_utf8_lossy(&output.stderr)
                    )));
                }
            }
            if let Some(hook) = &self.hooks {
                hook.apply(root)?;
            }
            Ok(())
        })
    }
}

pub(super) fn package_source(pkg: &Package) -> String {
    let mut source = format!("pkg {};\nbuild {{ cache \"out/.kio-cache/\";", pkg.name);
    for target in &pkg.targets {
        let id = target.id();
        source.push_str(&format!("target {id} {{ out \"out/{id}/\";"));
        if let Some(baseline) = target.latest_baseline() {
            source.push_str(&format!("baseline {baseline};"));
        }
        source.push_str("};");
    }
    source.push_str("}\nbridge { main }");
    let parsed = crate::pass::parser::parse_package_file(&source, Some(&pkg.name))
        .expect("validated package name and target catalog produce a package");
    crate::pretty::pretty_package_file(&parsed)
}

pub(super) fn main_source() -> String {
    let source = "mod main;\nhost type String role(str);\nhost fn print(p0: String);\npub fn main() { print(\"hello from Kio\\n\") }\n";
    let parsed = crate::pass::parser::parse(source).expect("the starter is a valid module");
    crate::pretty::pretty_module(&parsed)
}

#[cfg(test)]
mod tests {
    use super::super::validate_package_name;
    use super::*;
    use crate::build_target::BuildTarget;
    use crate::exit_code::ExitCode;

    fn init_at(root: &Path, name: &str) -> ExitCode {
        let request = Request {
            package: Some(Package {
                name: name.into(),
                targets: vec![BuildTarget::Js],
                readme: true,
                starter_deps: None,
            }),
            ..Request::default()
        };
        match Project::inspect(root, Command::Init)
            .and_then(|p| p.plan(root, request))
            .and_then(|p| p.apply(root))
        {
            Ok(()) => ExitCode::Success,
            Err(error) => error.code,
        }
    }

    #[test]
    fn init_package_source_is_canonical_and_preserves_ordinary_omitted_settings() {
        for name in ["hello", "_a", "constructor"] {
            let source = package_source(&Package {
                name: name.into(),
                targets: vec![BuildTarget::Js],
                readme: true,
                starter_deps: None,
            });
            let package = crate::pass::parser::parse_package_file(&source, Some(name)).unwrap();
            assert_eq!(crate::pretty::pretty_package_file(&package), source);
            assert!(!source.contains("namespace"), "{source}");
        }
    }

    #[test]
    fn every_target_has_a_canonical_starter() {
        let request = Package {
            name: "example".into(),
            targets: BuildTarget::ALL.to_vec(),
            readme: true,
            starter_deps: None,
        };
        let source = package_source(&request);
        let parsed = crate::pass::parser::parse_package_file(&source, Some("example")).unwrap();
        assert_eq!(crate::pretty::pretty_package_file(&parsed), source);
        for target in request.targets {
            assert!(
                source.contains(&format!("target {} ", target.id())),
                "{source}"
            );
        }
    }

    #[test]
    fn validates_package_names() {
        assert!(validate_package_name("hello").is_ok());
        assert!(validate_package_name("hello_world1").is_ok());
        assert!(validate_package_name("_a").is_ok());
        assert!(validate_package_name("_1a").is_err());
        assert!(validate_package_name("_").is_err());
        assert!(validate_package_name("_1").is_err());
        assert!(validate_package_name("_1_2").is_err());
        assert!(validate_package_name("").is_err());
        assert!(validate_package_name("Hello").is_err());
        assert!(validate_package_name("hello-world").is_err());
        assert!(validate_package_name("__internal").is_err());
    }

    #[test]
    fn init_writes_package_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(init_at(dir.path(), "hello"), ExitCode::Success);
        assert!(dir.path().join("hello.pkg.kio").is_file());
        assert!(dir.path().join("src/main.kio").is_file());
    }

    #[test]
    fn init_refuses_existing_package_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("hello.pkg.kio"), "").expect("write");
        assert_eq!(init_at(dir.path(), "hello"), ExitCode::Usage);
    }
}
