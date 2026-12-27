//! Resolve requested versions from the invoking checkout, before starting
//! any tool or assuming that a manager has already been installed.
use super::verified::Pin;
use serde_json::Value;
use std::{env, fs, path::Path};

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn document(path: &Path) -> Result<Value, String> {
    toml::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

pub(super) fn version<'a>(name: &str, value: &'a Value) -> Result<&'a str, String> {
    value
        .as_str()
        .or_else(|| value["version"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing version for {name}"))
}

pub(super) struct Config {
    declared: Value,
    locked: Value,
}

impl Config {
    pub fn load(root: &Path, suffix: &str) -> Result<Self, String> {
        let dir = root.join(".mise");
        Ok(Self {
            declared: document(&dir.join(format!("config{suffix}.toml")))?,
            locked: document(&dir.join(format!("mise{suffix}.lock")))?,
        })
    }

    pub fn tool(&self, name: &str) -> Result<String, String> {
        let entry = &self.declared["tools"][name];
        let v = version(name, entry)?;
        let locked = self.locked["tools"][name]
            .as_array()
            .ok_or_else(|| format!("missing lock for {name}"))?;
        if !locked
            .iter()
            .any(|item| item["version"] == v && options_match(entry, &item["options"]))
        {
            return Err(format!(
                "no matching lock for {name}@{v} and its requested options"
            ));
        }
        Ok(v.to_owned())
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.declared["tools"].get(name).is_some() || self.locked["tools"].get(name).is_some()
    }
}

// mise writes comma-separated component and target sets in sorted order.
fn options_match(entry: &Value, options: &Value) -> bool {
    let Some(fields) = entry.as_object() else {
        return true;
    };
    fields.iter().all(|(key, value)| match key.as_str() {
        // These fields control tool selection or install order. mise does
        // not record them among the installed tool's build options.
        // Executable paths are validated against the exact install during activation.
        "version" | "platforms" | "depends" | "bin_path" => true,
        // The HTTP backend serializes the extraction count as a decimal string.
        "strip_components" => options[key]
            .as_str()
            .and_then(|v| v.parse::<u64>().ok())
            .is_some_and(|n| value.as_u64() == Some(n)),
        "components" | "targets" => {
            let (Some(a), Some(b)) = (value.as_str(), options[key].as_str()) else {
                return false;
            };
            let parts = |text: &str| {
                text.split(',')
                    .map(str::to_owned)
                    .collect::<std::collections::BTreeSet<_>>()
            };
            parts(a) == parts(b)
        }
        _ => *value == options[key],
    })
}

struct Requirements {
    subject: &'static str,
    tools: &'static [&'static str],
}

pub(super) fn language_tool(name: &str) -> bool {
    super::CATALOG
        .hosts()
        .any(|h| requirements(h.name).is_ok_and(|r| r.tools.contains(&name)))
}

fn requirements(host: &str) -> Result<Requirements, String> {
    let (subject, tools): (&str, &[&str]) = match host {
        "js" => ("node", &["node"]),
        "ts" => ("npm:typescript", &["node", "npm:typescript"]),
        "python" => ("python", &["python", "node", "npm:pyright"]),
        "rust" => ("rust", &["rust"]),
        "go" => ("go", &["go"]),
        "java" => ("java", &["java", "maven"]),
        "swift" => ("swift", &["swift"]),
        "haskell" => ("ghcup", &["ghcup"]),
        _ => return Err(format!("missing installation requirements for {host}")),
    };
    Ok(Requirements { subject, tools })
}

pub(super) fn platform() -> Result<String, String> {
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("no manager bootstrap for {other}")),
    };
    Ok(format!("{}-{arch}", env::consts::OS))
}

fn release_field<'a>(release: &'a str, key: &str) -> Option<&'a str> {
    release
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .map(|s| s.trim_matches('"'))
}

fn browser_packages(release: &str) -> Result<Vec<String>, String> {
    let suffix = match (
        release_field(release, "ID="),
        release_field(release, "VERSION_ID="),
    ) {
        (Some("ubuntu"), Some("22.04")) | (Some("debian"), Some("12")) => "",
        (Some("ubuntu"), Some("24.04" | "26.04")) | (Some("debian"), Some("13")) => "t64",
        _ => return Err("browser setup requires a supported Debian or Ubuntu release".into()),
    };
    Ok(["libasound2", "libatk1.0-0", "libglib2.0-0", "libgtk-3-0"]
        .into_iter()
        .map(|base| format!("apt:{base}{suffix}"))
        .chain(
            [
                "libcairo-gobject2",
                "libcairo2",
                "libdbus-1-3",
                "libdbus-glib-1-2",
                "libfontconfig1",
                "libfreetype6",
                "libgdk-pixbuf-2.0-0",
                "libpango-1.0-0",
                "libpangocairo-1.0-0",
                "libx11-6",
                "libx11-xcb1",
                "libxcb-shm0",
                "libxcb1",
                "libxcomposite1",
                "libxcursor1",
                "libxdamage1",
                "libxext6",
                "libxfixes3",
                "libxi6",
                "libxrandr2",
                "libxrender1",
                "libxtst6",
                "fonts-liberation",
            ]
            .into_iter()
            .map(|package| format!("apt:{package}")),
        )
        .collect())
}

pub(super) fn system_packages(names: &[&str], release: &str) -> Vec<String> {
    let mut pkgs = Vec::new();
    if names.contains(&"swift") {
        let gcc = match (
            release_field(release, "ID="),
            release_field(release, "VERSION_ID="),
        ) {
            (Some("ubuntu"), Some("22.04")) => "11",
            (Some("ubuntu"), Some("26.04")) => "15",
            _ => "13",
        };
        pkgs.extend(
            [
                "binutils",
                "gnupg",
                "libc6-dev",
                "libcurl4-openssl-dev",
                "libedit2",
                &format!("libgcc-{gcc}-dev"),
                "libncurses-dev",
                "libpython3-dev",
                "libsqlite3-0",
                &format!("libstdc++-{gcc}-dev"),
                "libxml2-dev",
                "libz3-dev",
                "tzdata",
                "zlib1g-dev",
            ]
            .into_iter()
            .map(str::to_owned),
        );
    }
    if names.contains(&"ghcup") {
        pkgs.extend(["libgmp-dev".to_owned(), "libtinfo6".to_owned()]);
    }
    pkgs.into_iter()
        .map(|package| format!("apt:{package}"))
        .collect()
}

#[derive(Debug)]
pub(super) struct Recipe {
    pub platform: String,
    pub environment: &'static str,
    pub versions: Vec<(&'static str, String)>,
    pub prerequisites: Vec<String>,
    pub helpers: Vec<super::helpers::Tool>,
}

impl Recipe {
    pub fn load(repo: &Path, pins: &[Pin], names: &[&'static str]) -> Result<Self, String> {
        let environment = pins.first().ok_or("empty selection")?.id;
        for &pin in pins {
            if pin.id != environment {
                return Err("select one environment".into());
            }
            if let Some(message) = pin.restriction() {
                return Err(message.into());
            }
        }
        let mise = super::manager::Manager::load(repo)?;
        let platform = mise.platform;
        let manager = repo.join("tools/toolchains");
        let base = Config::load(repo, "")?;
        let helpers = super::helpers::resolve(repo, names, &base)?;
        let overlay = (environment != "development")
            .then(|| Config::load(repo, &format!(".{environment}")))
            .transpose()?;
        let mut names = vec![];
        for &pin in pins {
            let required = requirements(pin.host)?;
            // Helper tools can inherit the base version. The subject of a
            // named endpoint must come from that endpoint's configuration.
            if overlay
                .as_ref()
                .is_some_and(|c| c.declared["tools"].get(required.subject).is_none())
            {
                return Err(format!(
                    "missing {} pin for {environment}",
                    required.subject
                ));
            }
            for &name in required.tools {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let ids = helpers.iter().map(|t| t.id).collect::<Vec<_>>();
        super::helpers::validate(&ids, &names)?;
        let mut versions = vec![("mise", mise.version)];
        for &name in &names {
            let config = overlay
                .as_ref()
                .filter(|c| c.declared["tools"].get(name).is_some())
                .unwrap_or(&base);
            let value = config.tool(name)?;
            if name == "rust" {
                let rustup = document(&manager.join("rustup.toml"))?;
                if !rustup["platform"][&platform]["sha256"].is_string() {
                    return Err(format!("no verified rustup bootstrap for {platform}"));
                }
                versions.push(("rustup", version("rustup", &rustup)?.to_owned()));
            }
            versions.push((name, value));
            if name == "ghcup" {
                let delegated = document(&manager.join("ghcup.toml"))?;
                for (key, tool) in [("ghc", "ghc"), ("cabal", "cabal-install")] {
                    let table = &delegated[key];
                    let value = table.get(environment).unwrap_or(&table["development"]);
                    versions.push((tool, version(tool, value)?.to_owned()));
                }
            }
        }
        let prerequisites = if cfg!(target_os = "linux") {
            let release = fs::read_to_string("/etc/os-release").unwrap_or_default();
            let mut packages = system_packages(&names, &release);
            if helpers.iter().any(|t| t.id == "http:kio-firefox") {
                packages.extend(browser_packages(&release)?);
            }
            packages
        } else {
            vec![]
        };
        Ok(Self {
            platform,
            environment,
            versions,
            prerequisites,
            helpers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_prerequisites_follow_the_distribution() {
        for (release, gcc) in [("22.04", "11"), ("24.04", "13"), ("26.04", "15")] {
            let os = format!("ID=ubuntu\nVERSION_ID=\"{release}\"\n");
            let pkgs = system_packages(&["swift", "ghcup"], &os);
            assert!(pkgs.contains(&format!("apt:libgcc-{gcc}-dev")));
            assert!(pkgs.contains(&"apt:libtinfo6".to_owned()));
            assert_eq!(pkgs.len(), 16);
            assert!(system_packages(&["go"], &os).is_empty());
        }
    }
    #[test]
    fn archive_install_options_match_the_serialized_lock() {
        let request = serde_json::json!({"version":"1","strip_components":1,"bin_path":"."});
        assert!(options_match(
            &request,
            &serde_json::json!({"strip_components":"1"})
        ));
        assert!(!options_match(
            &request,
            &serde_json::json!({"strip_components":"2"})
        ));
        assert!(!options_match(&request, &serde_json::json!({})));
    }
    #[test]
    fn firefox_uses_the_host_distribution_package_names() {
        for (os, v, suffix) in [
            ("ubuntu", "22.04", ""),
            ("debian", "12", ""),
            ("ubuntu", "24.04", "t64"),
            ("ubuntu", "26.04", "t64"),
            ("debian", "13", "t64"),
        ] {
            let packages = browser_packages(&format!("ID={os}\nVERSION_ID=\"{v}\"")).unwrap();
            assert_eq!(packages.len(), 27);
            assert!(packages.contains(&format!("apt:libgtk-3-0{suffix}")));
            assert!(packages.contains(&"apt:libx11-6".to_owned()));
        }
        assert!(browser_packages("ID=unknown").is_err());
    }
    #[test]
    fn a_missing_component_cannot_satisfy_a_lock() {
        let tool = serde_json::json!({"version":"1","components":"rustfmt,clippy"});
        assert!(options_match(
            &tool,
            &serde_json::json!({"components":"clippy,rustfmt"})
        ));
        assert!(!options_match(
            &tool,
            &serde_json::json!({"components":"clippy"})
        ));
    }
}
