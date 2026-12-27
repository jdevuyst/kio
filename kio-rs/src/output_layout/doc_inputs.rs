//! File discovery shared by documentation rendering and output preflight.
//! A compiler without the renderer must still protect these inputs.

use super::{DocPaths, Layout};
use crate::path_display::DisplayPath;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{fs, io};

fn source_directory(path: &Path) -> bool {
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    !matches!(name, "target" | "out") && !name.starts_with('.')
}

pub(crate) fn collect_md_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            if source_directory(&path) {
                collect_md_files(&path, out)?;
            }
        } else if path.extension().and_then(|s| s.to_str()) == Some("md") {
            out.push(path);
        }
    }
    Ok(())
}

pub(crate) fn is_module(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(crate::file_kind::is_module_file)
}

/// Resolve Markdown references against the nearest enclosing package,
/// which can be different from the one that declares the documentation.
pub(crate) fn reference_package(start: &Path) -> Option<(PathBuf, crate::ast::PackageFile)> {
    for parent in start.ancestors() {
        let dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !crate::package_collection::is_package_entry(&entry).unwrap_or(false) {
                continue;
            }
            let path = entry.path();
            let Some(stem) = path
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(crate::file_kind::package_stem)
            else {
                continue;
            };
            let Ok(source) = fs::read_to_string(&path) else {
                continue;
            };
            if let Ok(manifest) = crate::pass::parser::parse_package_file(&source, Some(stem)) {
                return Some((path, manifest));
            }
        }
    }
    None
}

fn module_inputs(root: &Path) -> io::Result<Vec<PathBuf>> {
    let descend: fn(&Path) -> bool = match crate::package_collection::module_layout(root)? {
        crate::file_kind::ModuleLayout::Loose => source_directory,
        crate::file_kind::ModuleLayout::Package => |_| true,
    };
    let mut files = crate::package_collection::package_input_paths_in(root, descend)?;
    files.retain(|path| {
        is_module(path)
            || (path.is_symlink()
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(crate::file_kind::is_package_file))
    });
    Ok(files)
}

#[cfg(feature = "surface")]
pub(crate) fn module_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = module_inputs(root)?;
    files.retain(|path| is_module(path));
    Ok(files)
}

#[derive(Clone, Copy)]
pub(crate) enum AssetWalk {
    Protect,
    #[cfg(feature = "surface")]
    Copy,
}

/// Assets include linked subdirectories. Track the current ancestry so
/// two distinct destinations can still copy the same source directory.
pub(crate) fn assets(root: &Path, mode: AssetWalk) -> io::Result<Vec<PathBuf>> {
    fn walk(
        dir: &Path,
        mode: AssetWalk,
        stack: &mut BTreeSet<PathBuf>,
        files: &mut Vec<PathBuf>,
    ) -> io::Result<()> {
        let resolved = fs::canonicalize(dir)?;
        if !stack.insert(resolved.clone()) {
            // The incoming link is already recorded. Only a writer copying
            // this tree needs every branch to terminate.
            return match mode {
                AssetWalk::Protect => Ok(()),
                #[cfg(feature = "surface")]
                AssetWalk::Copy => Err(io::Error::other(format!(
                    "directory cycle in documentation assets at `{}`",
                    DisplayPath(dir)
                ))),
            };
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            files.push(path.clone());
            if path.is_dir() {
                walk(&path, mode, stack, files)?;
            }
        }
        stack.remove(&resolved);
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, mode, &mut BTreeSet::new(), &mut files)?;
    Ok(files)
}

impl Layout {
    /// Checking a declaration needs only directory relationships. Before a
    /// write, also protect input links whose targets can leave those trees.
    pub(crate) fn protect_doc_sources(
        &mut self,
        paths: &DocPaths,
        support: impl IntoIterator<Item = PathBuf>,
        mode: AssetWalk,
    ) -> Result<(), String> {
        let dir = &paths.md_src;
        if dir.is_dir() {
            let mut files = Vec::new();
            collect_md_files(dir, &mut files).map_err(|e| discovery_error(dir, e))?;
            self.protect_reference_packages(&files)?;
            let assets_root = dir.join("_assets");
            if paths.html_out.is_some() {
                if assets_root.is_dir() {
                    let entries =
                        assets(&assets_root, mode).map_err(|e| discovery_error(&assets_root, e))?;
                    files.extend(entries);
                }
                // Creating the output can make a dangling root link live.
                files.push(assets_root);
            }
            self.protect_links(files);
        }
        for dir in support {
            if dir.is_dir() {
                self.protect_links(module_inputs(&dir).map_err(|e| discovery_error(&dir, e))?);
            }
        }
        Ok(())
    }

    fn protect_reference_packages(&mut self, pages: &[PathBuf]) -> Result<(), String> {
        let dirs = pages
            .iter()
            .filter_map(|page| page.parent())
            .collect::<BTreeSet<_>>();
        let mut seen = BTreeSet::new();
        for dir in dirs {
            let Some((path, manifest)) = reference_package(dir) else {
                continue;
            };
            let root = path.parent().expect("manifest found in a directory");
            // The project's own modules and manifest already belong to the
            // package inventory. Preserve the access paths of other packages.
            if self.roots.iter().any(|known| known == root) || !seen.insert(path.clone()) {
                continue;
            }
            self.protect_input_link(&path);
            if manifest.bridge.is_some() {
                for module in module_inputs(root).map_err(|e| discovery_error(root, e))? {
                    self.protect_input_link(&module);
                }
            }
        }
        Ok(())
    }

    fn protect_links(&mut self, files: Vec<PathBuf>) {
        for file in files {
            if file.is_symlink() {
                self.protect_input_link(&file);
            }
        }
    }
}

fn discovery_error(dir: &Path, error: io::Error) -> String {
    format!(
        "cannot inspect documentation inputs in `{}`: {error}",
        DisplayPath(dir)
    )
}
