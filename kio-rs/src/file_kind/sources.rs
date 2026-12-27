use super::names::{
    ModuleLayout, REMAPPED, SRC, dep_stem, has_kio_extension, is_module_file, is_package_file,
};

/// Restrict traversal as well as reads. An unrelated tree must not have
/// to be accessible just because it shares a parent with a package.
pub(crate) struct PackageSources {
    pub layout: ModuleLayout,
    dependencies: std::collections::BTreeSet<String>,
}

impl PackageSources {
    pub(crate) fn from_root_files<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        let mut declared = false;
        let mut dependencies = std::collections::BTreeSet::new();
        for name in names {
            declared |= is_package_file(name);
            if let Some(dep) = dep_stem(name) {
                dependencies.insert(dep.to_owned());
            }
        }
        Self {
            layout: ModuleLayout::from_manifest(declared),
            dependencies,
        }
    }

    pub(crate) fn from_paths<'a>(
        root: &std::path::Path,
        files: impl IntoIterator<Item = &'a std::path::PathBuf>,
    ) -> Self {
        Self::from_root_files(
            files
                .into_iter()
                .filter(|path| path.parent() == Some(root))
                .filter_map(|path| path.file_name()?.to_str()),
        )
    }

    pub(crate) fn declares_dependency(&self, name: &str) -> bool {
        self.dependencies.contains(name)
    }

    pub(crate) fn visits(&self, relative: &std::path::Path) -> bool {
        use std::path::Path;
        if self.layout == ModuleLayout::Loose || relative.starts_with(SRC) {
            return true;
        }
        if self.dependencies.is_empty() {
            return false;
        }
        if Path::new(REMAPPED).starts_with(relative) {
            return true;
        }
        self.remapped_owner(relative).is_some()
    }

    fn remapped_owner<'a>(&self, relative: &'a std::path::Path) -> Option<&'a str> {
        let owner = relative
            .strip_prefix(REMAPPED)
            .ok()?
            .iter()
            .next()?
            .to_str()?;
        self.declares_dependency(owner).then_some(owner)
    }

    pub(crate) fn includes(&self, relative: &std::path::Path) -> bool {
        let Some(name) = relative.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        if self.layout == ModuleLayout::Loose {
            return has_kio_extension(name);
        }
        if is_module_file(name) {
            return relative.starts_with(SRC)
                || relative
                    .parent()
                    .is_some_and(|parent| self.remapped_owner(parent).is_some());
        }
        relative.parent() == Some(std::path::Path::new("")) && has_kio_extension(name)
    }
}
