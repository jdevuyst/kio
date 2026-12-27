//! The one recognizer for what kind of `.kio` file a path names.
//!
//! The filename suffix selects the expected grammar. The first declaration
//! identifies the file's kind and name within its package.
//!
//! - `<name>.pkg.kio` — a package file (the boundary contract).
//! - `<name>.sig.kio` — a package-signature changelog (`kio sig`).
//! - `<local>.dep.kio` — a dependency declaration (one direct
//!   cross-package dependency, keyed by its local name).
//! - `<local>.lock.kio` — a dependency lock file (the committed pin of
//!   what a remote dependency's floating `ref` resolved to).
//! - `<path>.kio` — a regular module file (everything else).
//!
//! File-kind is decided ad hoc at many sites (the package walk, the
//! formatter, the Kiodoc renderer, the LSP, the REPL, …). Before the
//! signature file existed, "ends with `.kio` and not `.pkg.kio`" was a
//! safe proxy for "module file"; with `<name>.sig.kio` in the tree that
//! proxy is wrong — a sig file parses as a module and fails
//! path-coherence. Routing every site through this module keeps the
//! non-module suffixes recognized in exactly one place.

mod names;
pub use names::*;
#[cfg(feature = "cli")]
mod sources;
#[cfg(feature = "cli")]
pub(crate) use sources::PackageSources;

#[cfg(feature = "cli")]
pub(crate) const ORIGINALS: &str = "deps/orig";

impl ModuleLayout {
    /// The remaining path (including its extension) spells the module name.
    pub(crate) fn module_path(self, relative: &std::path::Path) -> Option<&std::path::Path> {
        match self {
            Self::Loose => Some(relative),
            Self::Package => relative
                .strip_prefix(SRC)
                .or_else(|_| relative.strip_prefix(REMAPPED))
                .ok(),
        }
    }
}

#[cfg(feature = "repl-core")]
impl PackageSources {
    /// Synthetic prompt modules use the same locations as the modules
    /// they extend. A private child of a dependency stays in its tree.
    pub(crate) fn prompt_path(&self, root: &std::path::Path, name: &str) -> std::path::PathBuf {
        let dir = match self.layout {
            ModuleLayout::Loose => root.to_owned(),
            ModuleLayout::Package
                if name
                    .split_once('/')
                    .is_some_and(|(owner, _)| self.declares_dependency(owner)) =>
            {
                root.join(REMAPPED)
            }
            ModuleLayout::Package => root.join(SRC),
        };
        dir.join(format!("{name}.kio"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_file_excludes_package_sig_dep_and_lock() {
        assert!(is_module_file("main.kio"));
        assert!(is_module_file("a/b/c.kio"));
        assert!(!is_module_file("app.pkg.kio"));
        assert!(!is_module_file("app.sig.kio"));
        assert!(!is_module_file("foobar.dep.kio"));
        assert!(!is_module_file("foobar.lock.kio"));
        assert!(!is_module_file("README.md"));
    }

    #[test]
    fn package_sig_dep_and_lock_are_distinct() {
        assert!(is_package_file("app.pkg.kio"));
        assert!(!is_package_file("app.sig.kio"));
        assert!(!is_package_file("foobar.dep.kio"));
        assert!(!is_package_file("foobar.lock.kio"));
        assert!(is_sig_file("app.sig.kio"));
        assert!(!is_sig_file("app.pkg.kio"));
        assert!(!is_sig_file("foobar.dep.kio"));
        assert!(is_dep_file("foobar.dep.kio"));
        assert!(!is_dep_file("app.pkg.kio"));
        assert!(!is_dep_file("app.sig.kio"));
        assert!(!is_dep_file("foobar.lock.kio"));
        assert!(is_lock_file("foobar.lock.kio"));
        assert!(!is_lock_file("foobar.dep.kio"));
        assert!(!is_lock_file("app.pkg.kio"));
        assert!(has_kio_extension("app.sig.kio"));
        assert!(has_kio_extension("app.pkg.kio"));
        assert!(has_kio_extension("foobar.dep.kio"));
        assert!(has_kio_extension("foobar.lock.kio"));
        assert!(has_kio_extension("app.kio"));
    }

    #[test]
    fn stems_strip_the_right_suffix() {
        assert_eq!(package_stem("app.pkg.kio"), Some("app"));
        assert_eq!(package_stem("app.sig.kio"), None);
        assert_eq!(sig_stem("app.sig.kio"), Some("app"));
        assert_eq!(sig_stem("app.pkg.kio"), None);
        assert_eq!(dep_stem("foobar.dep.kio"), Some("foobar"));
        assert_eq!(dep_stem("app.pkg.kio"), None);
        assert_eq!(dep_stem("app.sig.kio"), None);
        assert_eq!(lock_stem("foobar.lock.kio"), Some("foobar"));
        assert_eq!(lock_stem("foobar.dep.kio"), None);
        assert_eq!(lock_stem("app.pkg.kio"), None);
    }
}
