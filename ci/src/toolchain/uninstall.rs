//! Select exact installed versions before delegating any removal.
use super::{
    inventory::{Inventory, Pins, Tool},
    store,
};
use crate::presentation;
use std::{collections::BTreeSet, path::Path};

enum Request<'a> {
    List,
    All,
    Obsolete { keep_worktree_pins: bool },
    Named(Vec<&'a str>),
}
impl<'a> Request<'a> {
    fn parse(action: &str, args: &'a [String]) -> Result<(Self, bool), String> {
        if action == "list" {
            return Ok((Self::List, true));
        }
        let mut dry = false;
        let mut keep_worktree_pins = false;
        let mut names = Vec::new();
        for name in args {
            match name.as_str() {
                "--dry-run" if !dry => dry = true,
                "--keep-worktree-pins" if !keep_worktree_pins => keep_worktree_pins = true,
                name => names.push(name),
            }
        }
        let req = match names.as_slice() {
            ["--obsolete"] => Self::Obsolete { keep_worktree_pins },
            _ if keep_worktree_pins => {
                return Err("--keep-worktree-pins requires --obsolete".into());
            }
            ["--all"] => Self::All,
            _ if names.is_empty() || names.iter().any(|s| s.is_empty() || s.starts_with('-')) => {
                return Err("select installed tools by name or name@version, or use --obsolete or --all alone".into());
            }
            _ => Self::Named(names),
        };
        Ok((req, dry))
    }

    fn select<'b>(
        &self,
        inventory: &'b Inventory,
        pins: &Pins,
        siblings: &[(std::path::PathBuf, Pins)],
    ) -> Result<Vec<&'b Tool>, String> {
        let mut found = BTreeSet::new();
        let mut result = Vec::new();
        for tool in &inventory.tools {
            let id = tool.id();
            match self {
                Self::List | Self::All => {}
                Self::Obsolete { keep_worktree_pins } => {
                    if pins.requires(tool)
                        || (*keep_worktree_pins
                            && siblings.iter().any(|(_, other)| other.requires(tool)))
                    {
                        continue;
                    }
                }
                Self::Named(args) => {
                    let mut matches = args.iter().filter(|s| **s == id || **s == tool.name);
                    let Some(name) = matches.next() else {
                        continue;
                    };
                    if matches.next().is_some() {
                        return Err(format!("more than one selector matches {id}"));
                    }
                    found.insert(*name);
                }
            }
            result.push(tool);
        }
        if let Self::Named(names) = self
            && let Some(name) = names.iter().find(|s| !found.contains(**s))
        {
            return Err(format!(
                "no matching installation for {name:?}. Use kio-ci toolchain list --installed"
            ));
        }
        Ok(result)
    }
}

pub(super) fn command(from: &Path, action: &str, args: &[String]) -> Result<i32, String> {
    let (request, dry) = Request::parse(action, args)?;
    let repo = crate::clean::checkout(from)?;
    let root = store::resolve(&repo)?;
    if root.is_symlink() {
        return Err("cannot manage a linked toolchain store".into());
    }
    let mut rows = Vec::new();
    if let Some(dir) = std::env::var_os("KIO_GENERAL_MISE_DATA_DIR")
        && !dir.is_empty()
        && Path::new(&dir) != root.join("mise/helpers")
    {
        rows.push(format!(
            "External helpers stay in place. Inspect {}",
            Path::new(&dir).display()
        ));
    }
    let inventory = presentation::during("Measuring installed tools", || Inventory::scan(&root))?;
    let list = matches!(request, Request::List);
    let strict = matches!(
        request,
        Request::Obsolete {
            keep_worktree_pins: true
        }
    );
    let pins = match Pins::load(&repo, &root, &inventory) {
        Ok(pins) => pins,
        Err(e) if matches!(request, Request::Obsolete { .. }) => return Err(e),
        Err(e) => {
            eprintln!("Could not check the current pins: {e}");
            Pins::default()
        }
    };
    let mut siblings = Vec::new();
    let worktrees = crate::git::worktrees(&repo)?;
    for path in &worktrees {
        if path.canonicalize().ok().as_ref() == Some(&repo) {
            continue;
        }
        match Pins::load(path, &root, &inventory) {
            Ok(pins) => siblings.push((path.clone(), pins)),
            Err(e) if strict => {
                return Err(format!("cannot verify pins in {}: {e}", path.display()));
            }
            Err(e) => eprintln!("Could not check pins in {}: {e}", path.display()),
        }
    }
    let selected = request.select(&inventory, &pins, &siblings)?;
    rows.push(format!(
        "{}  {}",
        presentation::heading(if list {
            "Installed tools"
        } else {
            "Toolchain cleanup"
        }),
        root.display()
    ));
    let mut total = 0u128;
    let mut removing = 0u128;
    for tool in &inventory.tools {
        total += tool.bytes as u128;
        let chosen = !list && selected.contains(&tool);
        if chosen {
            removing += tool.bytes as u128;
        }
        let label = if list {
            "tool"
        } else if chosen {
            "remove"
        } else {
            "keep"
        };
        rows.push(format!(
            "  {:>11}  {label:<6}  {:<32} {}",
            presentation::size(tool.bytes.into()),
            tool.id(),
            root.join(&tool.relative).display()
        ));
        if !list && pins.requires(tool) {
            if chosen {
                rows.push(format!(
                    "                   Warning: this checkout may need to reinstall {}",
                    tool.id()
                ));
            } else if matches!(request, Request::Obsolete { .. }) {
                rows.push("                   Required by this checkout".to_owned());
            }
        }
        for (dir, other) in &siblings {
            if other.requires(tool) && (chosen || (strict && !pins.requires(tool))) {
                rows.push(format!(
                    "                   {} {}",
                    if chosen {
                        "Warning: may need reinstall in"
                    } else {
                        "Pinned by"
                    },
                    dir.display()
                ));
            }
        }
    }
    let mut other = 0u128;
    for path in &inventory.other {
        let size = crate::clean::measure(&root.join(path), false)? as u128;
        other += size;
        rows.push(format!(
            "  {:>11}  keep    Outside managed versions. Inspect {}",
            presentation::size(size),
            root.join(path).display()
        ));
        if path.starts_with("verification")
            && let Some((_, version)) = super::inventory::verus_versions(&root, path)?
            && !list
            && selected
                .iter()
                .any(|tool| tool.name == "rust" && tool.version == version)
        {
            rows.push(format!(
                "                 Warning: this Verus installation may need rust@{version} reinstalled."
            ));
        }
    }
    rows.push(format!(
        "{} installed versions, {}. This store can serve multiple worktrees.",
        inventory.tools.len(),
        presentation::size(total)
    ));
    if root.is_dir()
        && root.canonicalize().map_err(|e| e.to_string())?
            == crate::git::primary(&repo)?
                .canonicalize()
                .map_err(|e| e.to_string())?
                .join(".toolchains")
    {
        let all = presentation::during("Measuring retained files", || {
            crate::clean::measure(&root, false)
        })? as u128;
        let remainder = all.saturating_sub(total + other);
        rows.push(format!(
            "Store total {}. Manager data, downloads and other files outside the listed paths account for {}.",
            presentation::size(all),
            presentation::size(remainder)
        ));
    }
    if list {
        rows.push("Preview removal with kio-ci toolchain uninstall TOOL@VERSION --dry-run or kio-ci toolchain uninstall --obsolete --dry-run.".to_owned());
    } else {
        rows.push(format!(
            "Selected {} versions ({}). Retaining {} of managed versions.",
            selected.len(),
            presentation::size(removing),
            presentation::size(total - removing)
        ));
        rows.push("Quit independent users first. Reinstallation may require a download. System tools and personal stores stay in place.".to_owned());
    }
    if dry && !list && !selected.is_empty() {
        rows.push(
            "Preview only. Removal rechecks ownership, active users and the required managers."
                .to_owned(),
        );
    }
    if !presentation::write_lines(std::io::stdout().lock(), rows)? {
        if list || dry {
            return Ok(0);
        }
        return Err("Tool selection could not be displayed. Nothing removed.".into());
    }
    if dry || selected.is_empty() {
        return Ok(0);
    }
    let _guards = readers(&worktrees)?;
    protect_paths(
        &worktrees,
        selected.iter().map(|tool| root.join(&tool.relative)),
    )?;
    let _writer = writer(&repo, &root)?;
    if Inventory::scan(&root)? != inventory {
        return Err("installation inventory changed. Repeat the preview".into());
    }
    let plan = super::remove::plan(&repo, &root, &selected)?;
    let count = plan.len();
    for (done, op) in plan.into_iter().enumerate() {
        op.run(&root)
            .map_err(|e| format!("Removed {done} of {count} versions. {e}"))?;
    }
    Ok(0)
}

pub(super) fn protect_paths(
    worktrees: &[std::path::PathBuf],
    entries: impl Iterator<Item = std::path::PathBuf>,
) -> Result<(), String> {
    let entries = entries
        .map(|p| {
            p.canonicalize()
                .map_err(|e| format!("{}: {e}", p.display()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for checkout in worktrees {
        if !checkout.try_exists().map_err(|e| e.to_string())? {
            continue;
        }
        let root = checkout.canonicalize().map_err(|e| e.to_string())?;
        let mut paths = Vec::new();
        for path in &entries {
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            if rel.components().any(|part| {
                part.as_os_str().eq_ignore_ascii_case("scratchpad")
                    || part.as_os_str().eq_ignore_ascii_case(".git")
            }) {
                return Err(format!(
                    "refusing cleanup inside private state at {}",
                    path.display()
                ));
            }
            paths.push(rel.to_owned());
        }
        crate::clean::untracked(&root, &paths)?;
    }
    Ok(())
}

pub(super) fn readers(worktrees: &[std::path::PathBuf]) -> Result<Vec<std::fs::File>, String> {
    let mut guards = Vec::new();
    for checkout in worktrees {
        if checkout
            .join("ci/Cargo.toml")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            guards.push(
                crate::clean::guard(checkout, true)
                    .map_err(|e| format!("{}: {e}", checkout.display()))?,
            );
        }
    }
    Ok(guards)
}

pub(super) fn writer(repo: &Path, root: &Path) -> Result<store::Writer, String> {
    // A redirected directory is not by itself evidence that Kio owns it.
    // An initialized external installation has the pinned manager and a
    // verified copy of the invoking checkout's setup inputs.
    let primary = crate::git::primary(repo)?;
    if root.canonicalize().map_err(|e| e.to_string())?
        != primary
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join(".toolchains")
    {
        let verify = || -> Result<(), String> {
            let req = super::request::Request::parse("plan", &["rust".into()])?;
            let recipe = super::recipe::Recipe::load(repo, &req.groups[0], &[])?;
            super::snapshot::select(repo, root, &recipe, None)?;
            super::manager::Manager::load(repo)?.installed(root)?;
            Ok(())
        };
        verify().map_err(|e| format!("cannot establish ownership of the redirected store: {e}"))?;
    }
    if root
        .join("setup.lock")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("the setup lock is held. Retry after installation finishes".into());
    }
    store::Writer::acquire(root)
}
