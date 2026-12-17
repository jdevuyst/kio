//! Reusable downloads only. Keep manager state, offline catalogs and
//! installed tools, including tools whose installers call them caches.
use super::{attest::GHCUP_HOME, inventory::children, store, uninstall};
use crate::{clean, presentation};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn archives(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for name in [
        "mise/cache/downloads-cas",
        "mise/cache/npm",
        "mise/cache/npm-meta",
        "mise/data/downloads",
        "mise/helpers/downloads",
        "npm/cache/_cacache",
        "cargo-manager/registry/cache",
        "cargo-manager/registry/src",
    ] {
        let rel = Path::new(name);
        if let Some(m) = clean::local(root, rel)? {
            if !m.is_dir() {
                return Err(format!(
                    "expected download directory {}",
                    root.join(rel).display()
                ));
            }
            paths.push(rel.to_owned());
        }
    }
    for path in children(root, &Path::new(GHCUP_HOME).join("cache"))? {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if (name.starts_with("ghc-") || name.starts_with("cabal-install-"))
            && [".tar.xz", ".tar.gz", ".tar.bz2", ".zip"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            && clean::local(root, &path)?.is_some_and(|m| m.is_file())
        {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn selection(store: &Path, home: &Path) -> Result<Vec<PathBuf>, String> {
    let mut selected = archives(store)?
        .into_iter()
        .map(|rel| store.join(rel))
        .collect::<Vec<_>>();
    for arch in ["arm64", "x64"] {
        let rel = crate::cache::editor_archive(arch);
        if clean::local(home, &rel)?.is_some_and(|m| m.is_file()) {
            selected.push(home.join(rel));
        }
    }
    Ok(selected)
}

pub(crate) fn downloads(preview: bool) -> Result<i32, String> {
    let repo = clean::checkout(Path::new("."))?;
    let root = store::resolve(&repo)?;
    if root.is_symlink() {
        return Err("cannot manage a linked toolchain store".into());
    }
    let home = crate::cache::editor_cache_home()?;
    let measure = || -> Result<Vec<_>, String> {
        selection(&root, &home)?
            .into_iter()
            .map(|p| Ok((clean::bytes(&p)?, p)))
            .collect()
    };
    let items = presentation::during("Measuring shared downloads", measure)?;
    let mut total = 0u128;
    for (size, p) in &items {
        total += u128::from(*size);
        println!(
            "  {:>11}  {}",
            presentation::size((*size).into()),
            p.display()
        );
    }
    println!(
        "{} of shared downloads. Installed tools and offline catalogs stay in place.",
        presentation::size(total)
    );
    if preview {
        println!(
            "Stop independent builds first. Use kio-ci cache clear downloads to remove these files. Later setup or builds may need a network connection."
        );
        return Ok(0);
    }
    if items.is_empty() {
        return Ok(0);
    }
    let worktrees = crate::git::worktrees(&repo)?;
    let _guards = uninstall::readers(&worktrees)?;
    uninstall::protect_paths(&worktrees, items.iter().map(|(_, p)| p.clone()))?;
    let _writer = if items.iter().any(|(_, p)| p.starts_with(&root)) {
        Some(uninstall::writer(&repo, &root)?)
    } else {
        None
    };
    if measure()? != items {
        return Err("downloads changed during inspection. Repeat the preview".into());
    }
    for (_, path) in items {
        if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        }
        .map_err(|e| format!("{}: {e}", path.display()))?;
        println!("Removed {}", path.display());
    }
    Ok(0)
}
