//! Resolve the entire request before taking any installation locks.
//! All tools that share an environment can be installed together.
use super::{
    CATALOG, Endpoints, Host,
    helpers::Profile,
    languages,
    verified::{Pin, selection},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq)]
enum Set {
    Supported,
    Portability,
}

fn platform(os: &str, set: Set) -> Result<Vec<&'static Host>, String> {
    match (os, set) {
        ("linux", Set::Supported) => Ok(CATALOG.hosts().collect()),
        ("linux", Set::Portability) => languages(["js", "ts", "rust"].into_iter()),
        ("macos", _) => languages(["js", "ts", "rust", "swift"].into_iter()),
        ("windows", _) => languages(std::iter::once("rust")),
        _ => Err(format!("unsupported setup platform {os}")),
    }
}

pub(super) struct Request {
    pub hosts: Vec<&'static Host>,
    pub groups: Vec<Vec<Pin>>,
    pub helpers: Vec<&'static str>,
}

enum Choice<'a> {
    Explicit(&'a str),
    Set(Set),
}

impl Request {
    pub fn parse(action: &str, args: &[String]) -> Result<Self, String> {
        let (mut choice, mut environment, mut baseline, mut endpoint, mut tests) =
            (None, None, None, None, false);
        let mut profile = None;
        let mut extra = None;
        for arg in args {
            match arg.as_str() {
                "--supported-set" if choice.is_none() => choice = Some(Choice::Set(Set::Supported)),
                "--portability-set" if choice.is_none() => {
                    choice = Some(Choice::Set(Set::Portability))
                }
                "--minimal" if profile.is_none() => profile = Some(Profile::Minimal),
                "--core" if profile.is_none() => profile = Some(Profile::Core),
                "--minimal" | "--core" => return Err("select --minimal or --core once".into()),
                value if value.starts_with("--helpers=") && extra.is_none() => {
                    extra = value.strip_prefix("--helpers=")
                }
                "--for-tests" if !tests => tests = true,
                value if !value.starts_with('-') && choice.is_none() => {
                    choice = Some(Choice::Explicit(value))
                }
                value => match value.split_once('=') {
                    Some(("--environment", id)) if !id.is_empty() && environment.is_none() => {
                        environment = Some(id)
                    }
                    Some(("--baseline", name)) if !name.is_empty() && baseline.is_none() => {
                        baseline = Some(name)
                    }
                    Some(("--endpoint", value)) if endpoint.is_none() => {
                        endpoint = Some(match value {
                            "lower" => Endpoints::Lower,
                            "upper" => Endpoints::Upper,
                            "both" => Endpoints::Both,
                            _ => return Err("choose --endpoint=lower, upper or both".into()),
                        })
                    }
                    _ => return Err(format!("unexpected toolchain argument {arg:?}")),
                },
            }
        }
        let os = std::env::consts::OS;
        let explicit = matches!(choice, Some(Choice::Explicit(_)));
        if (profile.is_some() || extra.is_some())
            && (tests || baseline.is_some() || environment.is_some() || action == "list")
        {
            return Err("helpers require a single development environment".into());
        }
        let mut hosts = match choice {
            Some(Choice::Explicit(names)) => languages(names.split(','))?,
            Some(Choice::Set(set)) => platform(os, set)?,
            None if profile.is_some() => Vec::new(),
            None if matches!(action, "install" | "env") => {
                return Err(format!("{action} requires languages or an explicit set"));
            }
            None if action == "list" => CATALOG.hosts().collect(),
            None => platform(os, Set::Supported)?,
        };
        let mut helpers = Vec::new();
        if let Some(profile) = profile {
            for host in languages(profile.languages(os).iter().copied())? {
                if !hosts.iter().any(|h| h.name == host.name) {
                    hosts.push(host);
                }
            }
            if os != "windows" {
                helpers.extend(profile.helpers(&super::recipe::platform()?));
            }
        }
        if let Some(names) = extra {
            for name in names.split(',') {
                let id = super::helpers::known(name)?;
                if helpers.contains(&id) {
                    return Err(format!("duplicate helper {id}"));
                }
                helpers.push(id);
            }
        }
        if endpoint.is_some() && baseline.is_none() {
            return Err("--endpoint requires --baseline".into());
        }
        if (tests && (baseline.is_some() || environment.is_some()))
            || (baseline.is_some() && environment.is_some())
        {
            return Err("choose one of --for-tests, --environment or --baseline".into());
        }
        if (action == "list" && environment.is_some())
            || (matches!(action, "list" | "key" | "env") && (tests || baseline.is_some()))
        {
            return Err(format!("unsupported selection for toolchain {action}"));
        }
        let groups = if action == "list" {
            vec![]
        } else if let Some(name) = baseline {
            if !explicit || hosts.len() != 1 {
                return Err("--baseline requires one explicit language".into());
            }
            let host = hosts[0];
            let base = host
                .baselines
                .iter()
                .find(|b| b.name == name)
                .ok_or_else(|| format!("unknown {} baseline {name}", host.name))?;
            endpoint
                .unwrap_or(Endpoints::Upper)
                .pins(host, base.execution.host_tool())
                .into_iter()
                .map(|p| vec![p])
                .collect()
        } else if tests {
            testing(&hosts)
        } else {
            vec![selection(&hosts, environment.unwrap_or("development"))?]
        };
        Ok(Self {
            hosts,
            groups,
            helpers,
        })
    }

    pub fn warn(&self) -> Result<(), String> {
        let supported = platform(std::env::consts::OS, Set::Supported)?;
        for host in &self.hosts {
            if !supported.iter().any(|h| h.name == host.name) {
                eprintln!(
                    "warning: {} setup is best-effort on this OS. Native prerequisites may require separate installation.",
                    host.name
                );
            }
        }
        Ok(())
    }
}

fn testing(hosts: &[&Host]) -> Vec<Vec<Pin>> {
    let mut groups = BTreeMap::<_, Vec<Pin>>::new();
    for &host in hosts {
        for base in host.baselines {
            // QuickJS is embedded. Keep the current independent Node host
            // available, but reserve Node 14 for the explicit offline check.
            let endpoints = if base.execution.ordinary_tool().is_some() {
                Endpoints::Both
            } else {
                Endpoints::Upper
            };
            for pin in endpoints.pins(host, base.execution.host_tool()) {
                let group = groups.entry(pin.id).or_default();
                if !group.contains(&pin) {
                    group.push(pin)
                }
            }
        }
    }
    groups.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_and_key_use_the_same_selection_as_install() {
        for set in [
            "--portability-set",
            "--supported-set",
            "rust",
            "--minimal",
            "--core",
        ] {
            let args = [set.to_owned()];
            let install = Request::parse("install", &args).unwrap();
            for action in ["plan", "key", "env", "verify"] {
                let request = Request::parse(action, &args).unwrap();
                assert_eq!(request.groups, install.groups);
                assert_eq!(request.helpers, install.helpers);
                assert_eq!(request.groups.len(), 1);
            }
        }
        for option in ["--for-tests", "--baseline=default", "--supported-set"] {
            assert!(Request::parse("env", &["rust".into(), option.into()]).is_err());
        }
        assert!(Request::parse("env", &[]).is_err());
    }

    #[test]
    fn supported_and_portability_sets_keep_their_platform_contract() {
        let names = |os, set| {
            platform(os, set)
                .unwrap()
                .iter()
                .map(|host| host.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names("linux", Set::Supported),
            [
                "js", "ts", "python", "rust", "go", "java", "swift", "haskell"
            ]
        );
        assert_eq!(names("linux", Set::Portability), ["js", "ts", "rust"]);
        for set in [Set::Supported, Set::Portability] {
            assert_eq!(names("macos", set), ["js", "ts", "rust", "swift"]);
            assert_eq!(names("windows", set), ["rust"]);
        }
    }

    #[test]
    fn minimal_supports_editing_without_python_browser_or_proofs() {
        let minimal = Request::parse("install", &["--minimal".into()]).unwrap();
        let core = Request::parse("install", &["--core".into()]).unwrap();
        let names = minimal.hosts.iter().map(|h| h.name).collect::<Vec<_>>();
        if cfg!(windows) {
            assert_eq!(names, ["rust"]);
            assert!(minimal.helpers.is_empty());
        } else {
            assert_eq!(names, ["js", "ts", "rust"]);
            let linter = if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
                "cargo:ryl"
            } else {
                "github:owenlamont/ryl"
            };
            assert!(minimal.helpers.contains(&linter));
            let extras = [
                "pipx",
                "pipx:mypy",
                "http:kio-firefox",
                "http:kio-lean",
                "http:kio-verus",
            ];
            for id in extras {
                assert!(!minimal.helpers.contains(&id));
                assert!(core.helpers.contains(&id));
            }
            assert!(minimal.helpers.iter().all(|h| core.helpers.contains(h)));
            assert_eq!(core.helpers.len(), minimal.helpers.len() + extras.len());
            let python = Request::parse("install", &["--minimal".into(), "python".into()]).unwrap();
            assert_eq!(
                python.hosts.iter().filter(|h| h.name == "python").count(),
                1
            );
        }
        for flags in [
            ["--minimal", "--core"],
            ["--core", "--minimal"],
            ["--minimal", "--minimal"],
            ["--minimal", "--for-tests"],
            ["--minimal", "--environment=development"],
        ] {
            assert!(Request::parse("install", &flags.map(String::from)).is_err());
        }
    }

    #[test]
    fn core_includes_only_the_common_tools_and_combines_without_duplicates() {
        let core = Request::parse("install", &["--core".into()]).unwrap();
        let names = core.hosts.iter().map(|h| h.name).collect::<Vec<_>>();
        if cfg!(windows) {
            assert_eq!(names, ["rust"]);
            assert!(core.helpers.is_empty());
        } else {
            assert_eq!(names, ["js", "ts", "python", "rust"]);
            assert!(core.helpers.contains(&"http:kio-lean"));
            assert!(core.helpers.contains(&"http:kio-verus"));
        }
        let all = Request::parse("env", &["--core".into(), "--supported-set".into()]).unwrap();
        let names = all
            .hosts
            .iter()
            .map(|h| h.name)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(names.len(), all.hosts.len());
        assert!(core.hosts.iter().all(|h| names.contains(h.name)));
        assert_eq!(all.helpers, core.helpers);
        for flags in [
            ["--core", "--for-tests"],
            ["--core", "--environment=development"],
            ["rust", "--helpers=cargo:cargo-mutants,cargo:cargo-mutants"],
            ["rust", "--helpers=node"],
            ["rust", "--helpers="],
        ] {
            assert!(Request::parse("install", &flags.map(String::from)).is_err());
        }
    }

    #[test]
    fn host_baselines_and_the_test_pool_choose_different_node_versions() {
        let ids = |args: &[&str]| {
            Request::parse(
                "plan",
                &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
            .unwrap()
            .groups
            .into_iter()
            .flatten()
            .map(|pin| (pin.host, pin.id))
            .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&["js,ts,java", "--for-tests"]),
            [
                ("js", "development"),
                ("ts", "development"),
                ("java", "development"),
                ("ts", "typescript5_0")
            ]
        );
        assert_eq!(
            ids(&["js", "--baseline=es2020", "--endpoint=both"]),
            [("js", "node14"), ("js", "development")]
        );
        assert_eq!(
            ids(&["java", "--baseline=v21", "--endpoint=both"]),
            [("java", "development")]
        );
        assert_eq!(ids(&["ts", "--baseline=v5_0"]), [("ts", "development")]);
    }
}
