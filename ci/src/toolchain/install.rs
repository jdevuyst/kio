//! Resolve the full selection before taking the shared setup lock. Keep
//! it through verification so success covers the tools a worker will use.
use super::{
    Environment, delegated,
    managed::managed,
    manager::{Manager, directory},
    recipe::Recipe,
    snapshot,
    store::Writer,
    verified::{self, Pin},
};
use std::{env, path::Path, process::Command};

pub(super) fn run(cmd: &mut Command, stage: &str) -> Result<(), String> {
    let status = cmd.status().map_err(|e| format!("{stage}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{stage} failed ({status})"))
    }
}

fn install_mise(root: &Path, recipe: &Recipe, setup: &Environment) -> Result<(), String> {
    let mut install = setup.command();
    install
        .env_remove("MISE_OFFLINE")
        .args(["install", "--locked", "-y"]);
    for (name, v) in recipe.direct() {
        install.arg(format!("{name}@{v}"));
    }
    if recipe.version("rust").is_some() {
        let cargo = root.join("cargo-manager");
        let path = env::join_paths(
            std::iter::once(cargo.join("bin")).chain(env::split_paths(&setup.search)),
        )
        .map_err(|e| e.to_string())?;
        install.env("CARGO_HOME", cargo).env("PATH", path);
    }
    if cfg!(target_os = "linux") && recipe.version("swift").is_some() {
        let home = directory(&directory(root, "swift")?, "gnupg")?;
        #[cfg(unix)]
        {
            use std::{fs, os::unix::fs::PermissionsExt};
            fs::set_permissions(&home, fs::Permissions::from_mode(0o700))
                .map_err(|e| e.to_string())?;
        }
        install
            .env("MISE_SWIFT_GPG_VERIFY", "1")
            .env("GNUPGHOME", home);
    }
    run(&mut install, "mise install")
}

pub(super) fn install(
    repo: &Path,
    root: &Path,
    pins: &[Pin],
    recipe: &Recipe,
) -> Result<Environment, String> {
    let manager = Manager::load(repo)?;
    let writer = Writer::acquire(root)?;
    let snapshot = snapshot::select(repo, root, recipe, Some(&writer))?;
    let mise = manager.install(root, &writer)?;
    let setup = managed(root, &snapshot, mise, recipe)?;
    eprintln!(
        "Installing {} in {}",
        recipe
            .direct()
            .map(|(name, v)| format!("{name}@{v}"))
            .collect::<Vec<_>>()
            .join(", "),
        recipe.environment
    );
    if !recipe.prerequisites.is_empty() {
        run(
            &mut prerequisite_command(setup.command(), &recipe.prerequisites),
            "system prerequisites",
        )?;
    }
    if recipe.version("rust").is_some() {
        delegated::rustup(repo, root, &writer, recipe, &setup)?;
    }
    install_mise(root, recipe, &setup)?;
    if recipe.version("ghcup").is_some() {
        delegated::haskell(repo, root, &writer, recipe, &setup)?;
    }
    if !recipe.helpers.is_empty() {
        let mut setup = setup;
        super::attest::verify(repo, root, recipe, &mut setup)?;
        super::helpers::install(&setup, root, &snapshot, recipe)?;
    }
    let tools = verified::from_recipe(repo, root, pins, recipe)?;
    for pin in pins {
        println!("verified {} {}", pin.host, pin.id);
    }
    Ok(tools)
}

fn prerequisite_command(mut manager: Command, packages: &[String]) -> Command {
    manager
        .env_remove("MISE_OFFLINE")
        .env("MISE_EXPERIMENTAL", "1")
        .args(["bootstrap", "packages", "apply", "--yes", "--update"])
        .args(packages);
    manager
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linux_prerequisites_keep_their_manager_qualifier() {
        let packages = super::super::recipe::system_packages(&["ghcup"], "ID=debian");
        let cmd = prerequisite_command(Command::new("mise"), &packages);
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            [
                "bootstrap",
                "packages",
                "apply",
                "--yes",
                "--update",
                "apt:libgmp-dev",
                "apt:libtinfo6"
            ]
        );
    }
}
