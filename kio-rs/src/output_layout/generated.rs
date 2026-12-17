//! Ownership of a selected output directory. Discovery may skip any
//! marked directory. Replacing its contents needs the expected identity.
use super::{Destination, Layout};
use crate::ast::TargetBlock;
use crate::build_target::BuildTarget;
use crate::package_collection::DISCOVERY_SKIP_MARKER as MARKER;
use crate::path_comparison::normalize;
use crate::path_display::DisplayPath;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::path::PathBuf;

/// Resolve parent traversal even when a preceding component is missing.
/// Keep a final symlink as an entry so replacement never follows it.
pub(crate) fn output_entry(path: &Path) -> Result<PathBuf, String> {
    let path = path.components().as_path();
    if !path
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return Ok(path.to_owned());
    }
    let resolved = match (path.parent(), path.file_name()) {
        (Some(parent), Some(leaf)) => normalize(parent).map(|parent| parent.join(leaf)),
        _ => normalize(path),
    };
    resolved.map_err(|e| format!("cannot resolve output `{}`: {e}", DisplayPath(path)))
}

#[derive(Debug)]
pub(crate) struct Owner {
    pub marker: String,
}

impl Owner {
    pub fn target(package: &str, target: &TargetBlock) -> Self {
        let backend = BuildTarget::from_id(&target.backend).expect("supported target");
        let language = match backend {
            BuildTarget::Js => "JavaScript",
            BuildTarget::Ts => "TypeScript",
            BuildTarget::Rust => "Rust",
            BuildTarget::Python => "Python",
            BuildTarget::Go => "Go",
            BuildTarget::Java => "Java",
            BuildTarget::Haskell => "Haskell",
            BuildTarget::Swift => "Swift",
            BuildTarget::KioPrime => "Kio′",
        };
        let identity = format!("target\t{}\t{}", backend.id(), target.name().escape_debug());
        Self::new(
            package,
            &identity,
            &format!("{language} output"),
            "build",
            "clean build",
            "target",
        )
    }

    #[cfg(feature = "surface")]
    pub fn documentation(package: &str, format: &str) -> Self {
        Self::new(
            package,
            &format!("doc\t{format}"),
            &format!("{format} documentation"),
            "doc build",
            "clean doc",
            "format",
        )
    }

    fn new(
        package: &str,
        identity: &str,
        contents: &str,
        build: &str,
        clean: &str,
        kind: &str,
    ) -> Self {
        let notice = format!(
            include_str!("notice.txt"),
            contents = contents,
            package = package,
            build = build,
            clean = clean,
            kind = kind
        );
        let marker = format!("{notice}\nkio-output-v1\t{package}\t{identity}\n");
        Self { marker }
    }

    /// Check the entry we will replace. A final symlink is removed
    /// itself, even if the configured spelling ends in a separator.
    pub fn inspect(&self, path: &Path) -> Result<bool, String> {
        let entry = output_entry(path)?;
        let path = entry.as_path();
        let error = |e| {
            format!(
                "cannot inspect output directory `{}`: {e}",
                DisplayPath(path)
            )
        };
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(error(e)),
            Ok(meta) if meta.is_symlink() => return Ok(true),
            Ok(meta) if !meta.is_dir() => {
                return Err(format!("output `{}` is not a directory", DisplayPath(path)));
            }
            Ok(_) => {}
        }
        if fs::read_dir(path)
            .map_err(error)?
            .next()
            .transpose()
            .map_err(error)?
            .is_none()
        {
            return Ok(true);
        }
        let marker = path.join(MARKER);
        match fs::symlink_metadata(&marker) {
            Ok(meta)
                if meta.is_file()
                    && meta.len() == self.marker.len() as u64
                    && fs::read(&marker).map_err(error)? == self.marker.as_bytes() =>
            {
                Ok(true)
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(error(e)),
            _ => Err(format!(
                "refusing to replace `{}` without a matching `{MARKER}` file. Move its contents aside or choose a different output directory.",
                DisplayPath(path)
            )),
        }
    }

    pub fn prepare(&self, path: &Path) -> Result<(), String> {
        self.inspect(path)?;
        let error = |e| {
            format!(
                "cannot prepare output directory `{}`: {e}",
                DisplayPath(path)
            )
        };
        crate::cache::prepare_output_directory(path).map_err(error)?;
        fs::File::create_new(path.join(MARKER))
            .and_then(|mut f| f.write_all(self.marker.as_bytes()))
            .map_err(error)
    }
}

impl Layout {
    /// Use the same preflight for all selected outputs. A preview never
    /// creates probes, and a missing directory stays missing.
    pub fn clean<'a>(
        &self,
        outputs: impl IntoIterator<Item = (PathBuf, &'a Owner)>,
        inputs: &BTreeMap<PathBuf, PathBuf>,
        dry_run: bool,
    ) -> Result<(), String> {
        let mut plan = Vec::new();
        let mut destinations = Vec::new();
        for (path, owner) in outputs {
            let path = output_entry(&path)?;
            let resolved = normalize(&path)
                .map_err(|e| format!("cannot resolve `{}`: {e}", DisplayPath(&path)))?;
            let dest = Destination {
                label: format!("`{}`", DisplayPath(&path)),
                path: resolved.clone(),
            };
            self.protect_destinations(std::slice::from_ref(&dest))?;
            let exists = owner.inspect(&path)?;
            if exists && !path.is_symlink() {
                destinations.push(dest);
            }
            plan.push((path, resolved, owner, exists));
        }
        if !dry_run {
            let admission = self.admit(&destinations, inputs)?;
            if let Some(error) = admission.failures.into_values().next() {
                return Err(error);
            }
        }
        for (path, resolved, owner, exists) in plan {
            let path = path.components().as_path();
            if !exists {
                println!("Already clean  {}", DisplayPath(path));
            } else if dry_run {
                println!("Would remove  {}", DisplayPath(path));
            } else {
                if normalize(path).as_ref().ok() != Some(&resolved) {
                    return Err(format!(
                        "destination changed during cleanup: `{}`",
                        DisplayPath(path)
                    ));
                }
                owner.inspect(path)?;
                crate::cache::remove_path_if_exists(path)
                    .map_err(|e| format!("cannot remove `{}`: {e}", DisplayPath(path)))?;
                println!("Removed  {}", DisplayPath(path));
            }
        }
        Ok(())
    }
}
