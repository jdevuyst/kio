//! Run the owning manager inside the same isolated homes as setup. Prepare
//! all commands before the first mutation. The bootstrap manager goes last.
use super::{
    delegated,
    inventory::{Owner, Tool},
    managed,
    manager::Manager,
    recipe,
};
use crate::clean::local;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

enum Action {
    Run(Command),
    File(PathBuf),
}
pub(super) struct Removal<'a> {
    tool: &'a Tool,
    action: Action,
}

fn executable(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    if !local(root, rel)?.is_some_and(|meta| meta.is_file()) {
        return Err(format!(
            "expected a regular executable at {}",
            root.join(rel).display()
        ));
    }
    Ok(root.join(rel))
}

fn only_file(root: &Path, tool: &Tool, bin: &str) -> Result<Action, String> {
    let path = tool
        .relative
        .join(format!("{bin}{}", env::consts::EXE_SUFFIX));
    let file = executable(root, &path)?;
    if super::inventory::children(root, &tool.relative)? != [path] {
        return Err(format!(
            "unexpected files in {}. Inspect this directory first",
            root.join(&tool.relative).display()
        ));
    }
    Ok(Action::File(file))
}

fn command(root: &Path, program: PathBuf, id: &str) -> Result<Command, String> {
    let env = managed::isolated(root, root, program, "development", id)?;
    let mut cmd = env.command();
    cmd.current_dir(root)
        .env("MISE_NO_CONFIG", "1")
        .env("MISE_YES", "1")
        .env("CARGO_HOME", root.join("cargo-manager"))
        .env_remove("RUSTUP_TOOLCHAIN")
        .stdin(Stdio::null());
    Ok(cmd)
}

fn mise(root: &Path, manager: &Path, tool: &Tool) -> Result<Action, String> {
    let id = tool.id();
    let make = || -> Result<Command, String> {
        let mut cmd = command(root, manager.to_owned(), &tool.name)?;
        if tool.owner == Owner::Helper {
            cmd.env("MISE_DATA_DIR", root.join("mise/helpers"));
        }
        Ok(cmd)
    };
    let path = PathBuf::from(managed::output(make()?.args(["where", &id]))?);
    let expected = root.join(&tool.relative);
    if !path.is_absolute()
        || path.canonicalize().map_err(|e| e.to_string())?
            != expected.canonicalize().map_err(|e| e.to_string())?
    {
        return Err(format!(
            "mise did not locate {id} in {}",
            expected.display()
        ));
    }
    let mut cmd = make()?;
    cmd.args(["uninstall", &id]);
    Ok(Action::Run(cmd))
}

fn rustup(repo: &Path, root: &Path, tool: &Tool) -> Result<Action, String> {
    let path = Path::new("cargo-manager/bin").join(format!("rustup{}", env::consts::EXE_SUFFIX));
    let exe = executable(root, &path)?;
    let manifest = recipe::document(&repo.join("tools/toolchains/rustup.toml"))?;
    let digest = manifest["platform"][recipe::platform()?]["sha256"]
        .as_str()
        .ok_or("missing rustup checksum")?;
    if !delegated::checked(&exe, digest)? {
        return Err("cannot authenticate the installed rustup".into());
    }
    let mut cmd = command(root, exe, "rust")?;
    cmd.args(["toolchain", "uninstall"])
        .arg(tool.relative.file_name().expect("installed version"));
    Ok(Action::Run(cmd))
}

fn ghcup(repo: &Path, root: &Path, tool: &Tool) -> Result<Action, String> {
    let version = recipe::Config::load(repo, "")?.tool("ghcup")?;
    let path = Path::new("mise/data/installs/ghcup")
        .join(&version)
        .join(format!("ghcup{}", env::consts::EXE_SUFFIX));
    let exe = executable(root, &path)?;
    if managed::output(command(root, exe.clone(), "ghcup")?.arg("--numeric-version"))? != version {
        return Err("unexpected GHCup version".into());
    }
    let mut cmd = command(root, exe, "ghcup")?;
    let catalog = delegated::ghcup_metadata(repo, root, None)?;
    cmd.args([
        "--offline",
        "--url-source",
        &catalog,
        "--metadata-fetching-mode",
        "Strict",
        "rm",
        "ghc",
        &tool.version,
    ]);
    Ok(Action::Run(cmd))
}

pub(super) fn plan<'a>(
    repo: &Path,
    root: &Path,
    tools: &[&'a Tool],
) -> Result<Vec<Removal<'a>>, String> {
    let mut manager = None;
    let mut plan = Vec::new();
    for &tool in tools {
        let action = match tool.owner {
            Owner::Helper | Owner::Language => {
                if manager.is_none() {
                    let pin = Manager::load(repo)?;
                    local(root, &Path::new("bootstrap").join(&pin.version))?;
                    manager = Some(pin.installed(root)?);
                }
                mise(root, manager.as_deref().expect("verified manager"), tool)?
            }
            Owner::Rust => rustup(repo, root, tool)?,
            Owner::Ghc => ghcup(repo, root, tool)?,
            // These two products are staged as single files by Kio itself.
            Owner::Cabal => only_file(root, tool, "cabal")?,
            Owner::Bootstrap => only_file(root, tool, "mise")?,
        };
        plan.push(Removal { tool, action });
    }
    Ok(plan)
}

impl Removal<'_> {
    pub fn run(self, root: &Path) -> Result<(), String> {
        let path = root.join(&self.tool.relative);
        let id = self.tool.id();
        if local(root, &self.tool.relative)?.is_none()
            || crate::clean::bytes(&path)? != self.tool.bytes
        {
            return Err(format!("installation changed during inspection: {id}"));
        }
        match self.action {
            Action::Run(mut cmd) => {
                managed::output(&mut cmd)?;
            }
            Action::File(file) => {
                fs::remove_file(file)
                    .and_then(|()| fs::remove_dir(&path))
                    .map_err(|e| format!("{id}: {e}"))?;
            }
        }
        if local(root, &self.tool.relative)?.is_some() {
            return Err(format!("manager retained {id} at {}", path.display()));
        }
        println!("Removed {id}");
        Ok(())
    }
}
