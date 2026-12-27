//! Installed tools are a filesystem inventory. A configuration snapshot
//! only describes a request and does not prove that any tool is present.
use super::recipe::document;
use crate::clean::{bytes, local};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Owner {
    Helper,
    Cabal,
    Ghc,
    Rust,
    Language,
    Bootstrap,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tool {
    pub owner: Owner,
    pub name: String,
    pub version: String,
    pub relative: PathBuf,
    pub bytes: u64,
}
impl Tool {
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Inventory {
    pub tools: Vec<Tool>,
    pub other: Vec<PathBuf>,
}

pub(super) fn children(root: &Path, dir: &Path) -> Result<Vec<PathBuf>, String> {
    let Some(metadata) = local(root, dir)? else {
        return Ok(Vec::new());
    };
    let path = root.join(dir);
    if !metadata.is_dir() {
        return Err(format!("expected directory {}", path.display()));
    }
    let mut entries = fs::read_dir(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .map(|entry| entry.map(|e| dir.join(e.file_name())))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort();
    Ok(entries)
}

fn name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("invalid installation path {}", path.display()))
}

fn version(id: &str, s: &str) -> bool {
    let version = match id {
        "java" => s.strip_prefix("temurin-").unwrap_or(s),
        _ => s,
    };
    let mut parts = version.split('.');
    parts
        .next()
        .is_some_and(|major| !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit()))
        && parts.all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-_".contains(&b))
        })
}

impl Inventory {
    fn add(
        &mut self,
        root: &Path,
        owner: Owner,
        id: &str,
        v: &str,
        path: &Path,
    ) -> Result<(), String> {
        if !version(id, v) {
            self.other.push(path.to_owned());
            return Ok(());
        }
        self.tools.push(Tool {
            owner,
            name: id.to_owned(),
            version: v.to_owned(),
            relative: path.to_owned(),
            bytes: bytes(&root.join(path))?,
        });
        Ok(())
    }

    fn mise(&mut self, root: &Path, dir: &str, owner: Owner) -> Result<(), String> {
        for path in children(root, Path::new(dir))? {
            if !local(root, &path)?.is_some_and(|m| m.is_dir()) {
                continue;
            }
            let backend = path.join(".mise.backend.toml");
            if !local(root, &backend)?.is_some_and(|m| m.is_file()) {
                self.other.push(path);
                continue;
            }
            let data = document(&root.join(backend))?;
            let id = data["short"].as_str().ok_or("missing mise backend name")?;
            // The Rust entries point to rustup's shared launcher.
            if id == "rust" {
                continue;
            }
            let valid = match owner {
                Owner::Helper => {
                    matches!(id, super::helpers::RYL | super::helpers::CARGO_RYL)
                        || super::helpers::known(id).is_ok()
                }
                _ => super::recipe::language_tool(id),
            };
            if !valid || name(&path)? != id.replace([':', '/', '@'], "-").replace("--", "-") {
                self.other.push(path);
                continue;
            }
            for folder in children(root, &path)? {
                let metadata = root
                    .join(&folder)
                    .symlink_metadata()
                    .map_err(|e| e.to_string())?;
                // Aliases such as "latest" and "6" are not installations.
                if metadata.is_dir() && !crate::cache::linked(&metadata) {
                    self.add(root, owner, id, name(&folder)?, &folder)?;
                }
            }
        }
        Ok(())
    }

    pub fn scan(root: &Path) -> Result<Self, String> {
        let mut result = Self::default();
        result.mise(root, "mise/data/installs", Owner::Language)?;
        result.mise(root, "mise/helpers/installs", Owner::Helper)?;
        let ghc = format!("{}/ghc", super::attest::GHCUP_HOME);
        for (dir, kind, id, bin) in [
            ("rustup/toolchains", Owner::Rust, "rust", "bin/rustc"),
            (ghc.as_str(), Owner::Ghc, "ghc", "bin/ghc"),
            ("ghcup/cabal", Owner::Cabal, "cabal-install", "cabal"),
            ("bootstrap", Owner::Bootstrap, "mise", "mise"),
        ] {
            for path in children(root, Path::new(dir))? {
                let v = name(&path)?;
                let binary = path.join(format!("{bin}{}", std::env::consts::EXE_SUFFIX));
                if !local(root, &path)?.is_some_and(|m| m.is_dir()) || !root.join(&binary).is_file()
                {
                    result.other.push(path);
                    continue;
                }
                let v = if kind == Owner::Rust {
                    let Some((version, _)) = v.split_once('-') else {
                        result.other.push(path);
                        continue;
                    };
                    version
                } else {
                    v
                };
                if v.parse::<super::Version>().is_err() {
                    result.other.push(path);
                    continue;
                }
                result.add(root, kind, id, v, &path)?;
            }
        }
        // Older and hand-installed proof tools have no matching uninstall
        // operation. Make their location visible but never guess ownership.
        for path in children(root, Path::new("verification"))? {
            result.other.push(path);
        }
        result
            .tools
            .sort_by(|a, b| (a.owner, &a.name, &a.version).cmp(&(b.owner, &b.name, &b.version)));
        Ok(result)
    }
}

#[derive(Default)]
pub(super) struct Pins(BTreeMap<String, BTreeSet<String>>);

impl Pins {
    fn keep(&mut self, name: &str, version: &str) {
        self.0
            .entry(name.into())
            .or_default()
            .insert(version.into());
    }
    pub fn requires(&self, tool: &Tool) -> bool {
        let pinned = |name: &str| {
            self.0
                .get(name)
                .is_some_and(|vs| vs.contains(&tool.version))
        };
        pinned(&tool.name)
            || (tool.owner == Owner::Helper && pinned(super::helpers::pin_name(&tool.name)))
    }
    fn checkout(&mut self, repo: &Path) -> Result<(), String> {
        let mut base = false;
        for name in [".mise", "mise"] {
            let config = repo.join(name);
            if !config.join("config.toml").is_file() {
                continue;
            }
            base = true;
            for file in children(repo, Path::new(name))? {
                let Some(id) = file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.strip_prefix("config"))
                    .and_then(|s| s.strip_suffix(".toml"))
                else {
                    continue;
                };
                let cfg = document(&repo.join(&file))?;
                let declared = cfg["tools"]
                    .as_object()
                    .ok_or("missing tool declarations")?;
                for (key, entry) in declared {
                    self.keep(key, super::recipe::version(key, entry)?);
                }
                let lock = document(&config.join(format!("mise{id}.lock")))?;
                for (key, entries) in lock["tools"].as_object().ok_or("missing tool locks")? {
                    for entry in entries.as_array().ok_or("invalid lock entries")? {
                        self.keep(key, super::recipe::version(key, entry)?);
                    }
                }
            }
        }
        if !base {
            return Err(format!(
                "cannot establish tool requirements for {}",
                repo.display()
            ));
        }
        let tools = repo.join("tools/toolchains");
        let manager = fs::read_to_string(tools.join("mise.version")).map_err(|e| e.to_string())?;
        self.keep("mise", manager.trim());
        let ghcup = document(&tools.join("ghcup.toml"))?;
        for (key, id) in [("ghc", "ghc"), ("cabal", "cabal-install")] {
            for entry in ghcup[key]
                .as_object()
                .ok_or("missing GHCup requirements")?
                .values()
            {
                self.keep(id, super::recipe::version(id, entry)?);
            }
        }
        Ok(())
    }
    pub fn load(repo: &Path, root: &Path, installed: &Inventory) -> Result<Self, String> {
        let mut pins = Self::default();
        pins.checkout(repo)?;
        // Retain the compiler used by the selected Verus, even if the
        // repository also tests a different Rust release.
        let proof_tools = installed
            .tools
            .iter()
            .filter(|t| t.name == "http:kio-verus" && pins.requires(t))
            .map(|t| &t.relative)
            .collect::<Vec<_>>();
        for tool in proof_tools {
            if let Some((_, rust)) = verus_versions(root, tool)? {
                pins.keep("rust", &rust);
            } else {
                return Err(format!("missing Rust version for {}", tool.display()));
            }
        }
        let declaration = repo.join("verification/verus/verus-version");
        if declaration.try_exists().map_err(|e| e.to_string())? {
            let pin = fs::read_to_string(&declaration).map_err(|e| e.to_string())?;
            for path in &installed.other {
                if path.starts_with("verification")
                    && let Some((verus, rust)) = verus_versions(root, path)?
                    && pin.trim() == verus
                {
                    pins.keep("rust", &rust);
                }
            }
        }
        Ok(pins)
    }
}

pub(super) fn verus_versions(root: &Path, tool: &Path) -> Result<Option<(String, String)>, String> {
    let path = tool.join("version.json");
    if local(root, &path)?.is_none() {
        return Ok(None);
    }
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(path)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    Ok(json["verus"]["toolchain"]
        .as_str()
        .and_then(|s| s.split_once('-'))
        .map(|(version, _)| {
            (
                json["verus"]["version"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                version.to_owned(),
            )
        }))
}

#[test]
fn cargo_ryl_has_its_own_installation_but_shares_the_release_pin() {
    let root = crate::scratch::new_directory(&std::env::temp_dir(), "kio-ryl-owner-").unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let version = super::recipe::Config::load(repo, "")
        .unwrap()
        .tool(super::helpers::RYL)
        .unwrap();
    let dir = root.join("mise/helpers/installs/cargo-ryl");
    fs::create_dir_all(dir.join(&version)).unwrap();
    fs::create_dir_all(dir.join("0.0.0")).unwrap();
    fs::write(dir.join(".mise.backend.toml"), "short = \"cargo:ryl\"\n").unwrap();
    let inventory = Inventory::scan(&root).unwrap();
    let pins = Pins::load(repo, &root, &inventory).unwrap();
    assert_eq!(inventory.tools.len(), 2);
    for tool in &inventory.tools {
        assert_eq!(tool.owner, Owner::Helper);
        assert_eq!(tool.id(), format!("cargo:ryl@{}", tool.version));
        assert_eq!(pins.requires(tool), tool.version == version);
    }
    fs::remove_dir_all(root).unwrap();
}
