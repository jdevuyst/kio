//! Discover complete local toolchains once, before planning cases.
pub(super) mod paths;
pub(super) mod probe;

use super::{Environment, Installation, Origin, Version};
use paths::executable;
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn on_path(name: &str) -> bool {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .any(|dir| executable(&dir, name).is_some())
}

fn xcrun(args: &[&str]) -> Option<PathBuf> {
    let mut command = Command::new("/usr/bin/xcrun");
    command.args(args);
    let answer = probe::stdout(command)?;
    let path = PathBuf::from(answer.trim_end_matches(['\r', '\n']));
    path.is_absolute().then_some(path)
}

pub(super) fn macos_sdk() -> Option<std::ffi::OsString> {
    env::var_os("SDKROOT")
        .filter(|s| !s.is_empty())
        .or_else(|| xcrun(&["--sdk", "macosx", "--show-sdk-path"]).map(PathBuf::into_os_string))
}

/// Resolve the SDK and native compiler directory before the pinned Intel
/// wasm-pack starts under translation on Apple Silicon.
pub(crate) fn wasm_pack() -> Result<Command, String> {
    let mut command = Command::new("wasm-pack");
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        let sdk = macos_sdk().ok_or("xcrun could not locate the macOS SDK")?;
        let clang = xcrun(&["--find", "clang"]).ok_or("xcrun could not locate clang")?;
        let bin = clang.parent().ok_or("clang has no parent directory")?;
        let search = env::var_os("PATH").unwrap_or_default();
        let path =
            env::join_paths(std::iter::once(bin.to_owned()).chain(env::split_paths(&search)))
                .map_err(|e| format!("cannot prepare wasm-pack PATH: {e}"))?;
        command.env("SDKROOT", sdk).env("PATH", path);
    }
    Ok(command)
}

impl Environment {
    fn prepare(host: &str, program: PathBuf, search: &[&Path]) -> Option<Self> {
        let path = env::var_os("PATH").unwrap_or_default();
        let search = env::join_paths(
            search
                .iter()
                .map(PathBuf::from)
                .chain(env::split_paths(&path)),
        )
        .ok()?;
        let mut vars = BTreeMap::from([
            ("MISE_AUTO_INSTALL", Some("0".into())),
            ("MISE_EXEC_AUTO_INSTALL", Some("0".into())),
            ("MISE_OFFLINE", Some("1".into())),
            ("RUSTUP_AUTO_INSTALL", Some("0".into())),
        ]);
        match host {
            "rust" => vars.extend([
                ("RUSTC", None),
                ("RUSTDOC", None),
                ("RUSTUP_TOOLCHAIN", None),
            ]),
            "go" => vars.extend([
                ("GOROOT", None),
                ("GOENV", Some("off".into())),
                ("GOTOOLCHAIN", Some("local".into())),
            ]),
            "python" => vars.extend([("PYTHONHOME", None)]),
            "java" => vars.extend([(
                "JAVA_HOME",
                Some(program.parent()?.parent()?.as_os_str().to_owned()),
            )]),
            "swift" if cfg!(target_os = "macos") => {
                let sdk = macos_sdk()?;
                vars.insert("SDKROOT", Some(sdk));
            }
            _ => {}
        }
        Some(Self {
            program,
            search,
            variables: vars.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        })
    }
}

pub(super) struct Tool {
    pub(super) command: &'static str,
    flag: &'static str,
    prefix: &'static str,
    siblings: &'static [&'static str],
    helpers: &'static [&'static str],
}

impl Tool {
    pub(super) fn for_host(host: &str) -> Option<Self> {
        let probe = |command, prefix| Self {
            command,
            prefix,
            flag: "--version",
            siblings: &[],
            helpers: &[],
        };
        Some(match host {
            // Only independent host tests use Node to run emitted JavaScript.
            "js" => probe("node", "v"),
            "ts" => Self {
                helpers: &["node"],
                ..probe("tsc", "Version ")
            },
            "python" => Self {
                helpers: &["node", "pyright"],
                ..probe(if cfg!(windows) { "python" } else { "python3" }, "Python ")
            },
            "rust" => Self {
                siblings: &["cargo"],
                ..probe("rustc", "rustc ")
            },
            "go" => Self {
                flag: "version",
                ..probe("go", "go version go")
            },
            "java" => Self {
                flag: "-version",
                siblings: &["java", "jar"],
                helpers: &["mvn"],
                ..probe("javac", "javac ")
            },
            "swift" => Self {
                siblings: &["swift", "swift-package"],
                ..probe("swiftc", "Swift version ")
            },
            "haskell" => Self {
                flag: "--numeric-version",
                siblings: &["ghc-pkg"],
                helpers: &["cabal"],
                ..probe("ghc", "")
            },
            _ => return None,
        })
    }

    pub(super) fn read_version(&self, env: &Environment) -> Option<Version> {
        let mut cmd = env.command();
        cmd.arg(self.flag);
        self.version(&probe::query(cmd)?)
    }

    fn version(&self, output: &str) -> Option<Version> {
        output.lines().find_map(|line| {
            let tail = if self.command == "swiftc" {
                line.split_once(self.prefix)?.1
            } else {
                line.strip_prefix(self.prefix)?
            };
            tail.split(char::is_whitespace).next()?.parse().ok()
        })
    }
}

/// Put a directory first only when it cannot shadow another selected
/// executable. If two directories shadow each other, try another helper.
pub(super) fn order<'a>(chosen: &[(&str, &'a Path)]) -> Option<Vec<&'a Path>> {
    let mut remaining = chosen.to_vec();
    let mut dirs = Vec::new();
    while !remaining.is_empty() {
        let &(_, next) = remaining.iter().find(|&&(_, dir)| {
            remaining
                .iter()
                .all(|&(name, owner)| dir == owner || executable(dir, name).is_none())
        })?;
        dirs.push(next);
        remaining.retain(|&(_, owner)| owner != next);
    }
    Some(dirs)
}

fn verify(
    host: &str,
    tool: &Tool,
    bin: &Path,
    chosen: &[(&str, &Path)],
    mypy: Option<&str>,
) -> Option<(Version, Environment)> {
    let environment = Environment::prepare(host, executable(bin, tool.command)?, &order(chosen)?)?;
    let run = |dir: &Path, name: &str, flag: &str| {
        let mut cmd = Command::new(executable(dir, name)?);
        environment.apply(&mut cmd);
        cmd.arg(flag);
        probe::query(cmd)
    };
    let version = tool.read_version(&environment)?;
    for &(name, dir) in &chosen[1..] {
        let output = run(dir, name, "--version")?;
        if name == "node" {
            Tool::for_host("js")?.version(&output)?;
        } else if name == "mypy" {
            let mut words = output.split_whitespace();
            let (Some("mypy"), Some(version)) = (words.next(), words.next()) else {
                return None;
            };
            if mypy.is_some_and(|pin| version != pin) {
                return None;
            }
        }
    }
    Some((version, environment))
}

fn with_helpers<'a, T>(
    helpers: &[(&'static str, Vec<&'a Path>)],
    chosen: &mut Vec<(&'static str, &'a Path)>,
    test: &impl Fn(&[(&str, &Path)]) -> Option<T>,
) -> Option<T> {
    let Some(((name, dirs), rest)) = helpers.split_first() else {
        return test(chosen);
    };
    for dir in dirs {
        chosen.push((name, dir));
        let result = with_helpers(rest, chosen, test);
        chosen.pop();
        if result.is_some() {
            return result;
        }
    }
    None
}

pub struct Search {
    directories: Vec<PathBuf>,
}

impl Search {
    pub fn from_system(toolchains_root: &Path) -> Self {
        Self {
            directories: paths::directories(toolchains_root),
        }
    }

    pub fn from_directories(dirs: Vec<PathBuf>) -> Self {
        Self {
            directories: paths::unique(dirs),
        }
    }

    pub fn discover(&self, host: &'static str) -> Result<Vec<Installation>, String> {
        self.discover_with(host, None)
    }

    pub(crate) fn discover_with(
        &self,
        host: &'static str,
        helper: Option<super::verified::Helper>,
    ) -> Result<Vec<Installation>, String> {
        let tool = Tool::for_host(host).ok_or_else(|| format!("no local probe for {host}"))?;
        self.candidates(host, tool, helper, None)
    }

    pub(crate) fn python_stubs(&self, mypy: &str) -> Result<Vec<Installation>, String> {
        let tool = Tool::for_host("python").ok_or("missing Python probe")?;
        self.candidates(
            "python",
            tool,
            Some(super::verified::Helper::Mypy),
            Some(mypy),
        )
    }

    pub(crate) fn guide(&self, host: &'static str) -> Result<Vec<Installation>, String> {
        let mut tool = Tool::for_host(host).ok_or_else(|| format!("no guide probe for {host}"))?;
        // The guide invokes the JDK directly. Maven belongs to the runner.
        if host == "java" {
            tool.helpers = &[];
        }
        self.candidates(host, tool, None, None)
    }

    fn candidates(
        &self,
        host: &'static str,
        tool: Tool,
        helper: Option<super::verified::Helper>,
        mypy: Option<&str>,
    ) -> Result<Vec<Installation>, String> {
        let helpers: Vec<_> = tool
            .helpers
            .iter()
            .copied()
            .chain(helper.map(super::verified::Helper::name))
            .map(|name| {
                (
                    name,
                    self.directories
                        .iter()
                        .filter(|dir| executable(dir, name).is_some())
                        .map(|d| d.as_path())
                        .collect(),
                )
            })
            .collect();
        let mut bins = HashSet::new();
        let mut versions = BTreeMap::new();
        for dir in &self.directories {
            let Some(program) = executable(dir, tool.command) else {
                continue;
            };
            let kit;
            let bin = if host == "java" {
                let Some(path) = paths::jdk_bin(&program) else {
                    continue;
                };
                kit = path;
                kit.as_path()
            } else if host == "swift"
                && let Some(path) = paths::swift_bin(dir)
            {
                kit = path;
                kit.as_path()
            } else {
                dir.as_path()
            };
            if !bins.insert(bin.to_owned())
                || !tool
                    .siblings
                    .iter()
                    .all(|name| executable(bin, name).is_some())
            {
                continue;
            }
            let mut chosen = vec![(tool.command, bin)];
            chosen.extend(tool.siblings.iter().map(|&name| (name, bin)));
            if let Some((version, environment)) = with_helpers(&helpers, &mut chosen, &|tools| {
                verify(host, &tool, bin, tools, mypy)
            }) {
                versions.entry(version).or_insert(environment);
            }
        }
        Ok(versions
            .into_iter()
            .map(|(version, environment)| Installation {
                host,
                version,
                origin: Origin::Local(environment),
            })
            .collect())
    }
}
