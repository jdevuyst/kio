/// The `.pkg.kio` package-file suffix.
pub const PKG_KIO_SUFFIX: &str = ".pkg.kio";

/// The `.sig.kio` package-signature-changelog suffix.
pub const SIG_KIO_SUFFIX: &str = ".sig.kio";

/// The `.dep.kio` dependency-declaration suffix.
pub const DEP_KIO_SUFFIX: &str = ".dep.kio";

/// The `.lock.kio` dependency-lock suffix.
pub const LOCK_KIO_SUFFIX: &str = ".lock.kio";

/// The bare `.kio` extension every Kio file shares.
pub const KIO_SUFFIX: &str = ".kio";

/// True when `filename` names a `.pkg.kio` package file.
pub fn is_package_file(filename: &str) -> bool {
    filename.ends_with(PKG_KIO_SUFFIX)
}

/// True when `filename` names a `.sig.kio` package-signature changelog.
pub fn is_sig_file(filename: &str) -> bool {
    filename.ends_with(SIG_KIO_SUFFIX)
}

/// True when `filename` names a `.dep.kio` dependency declaration.
pub fn is_dep_file(filename: &str) -> bool {
    filename.ends_with(DEP_KIO_SUFFIX)
}

/// True when `filename` names a `.lock.kio` dependency lock file.
pub fn is_lock_file(filename: &str) -> bool {
    filename.ends_with(LOCK_KIO_SUFFIX)
}

/// True when `filename` names a regular module file — it carries the
/// `.kio` extension but is none of the file-shape kinds (package,
/// signature, dependency declaration, or dependency lock).
///
/// This is the predicate every module walk wants: a `.sig.kio`, a
/// `.dep.kio`, a `.lock.kio`, and a `.pkg.kio` are each *not* a module,
/// so a site that means "is this a module source file?" must exclude
/// every such suffix, not just `.pkg.kio`.
pub fn is_module_file(filename: &str) -> bool {
    filename.ends_with(KIO_SUFFIX)
        && !is_package_file(filename)
        && !is_sig_file(filename)
        && !is_dep_file(filename)
        && !is_lock_file(filename)
}

/// True when `filename` carries the `.kio` extension, of any kind. Used
/// for coarse path-arg validation where the kind is decided later.
pub fn has_kio_extension(filename: &str) -> bool {
    filename.ends_with(KIO_SUFFIX)
}

/// The stem of a `<name>.pkg.kio` filename (`name`), or `None` when the
/// filename is not a package file.
pub fn package_stem(filename: &str) -> Option<&str> {
    filename.strip_suffix(PKG_KIO_SUFFIX)
}

/// The stem of a `<name>.sig.kio` filename (`name`), or `None` when the
/// filename is not a signature file.
pub fn sig_stem(filename: &str) -> Option<&str> {
    filename.strip_suffix(SIG_KIO_SUFFIX)
}

/// The stem of a `<local>.dep.kio` filename (the dependency's local
/// name), or `None` when the filename is not a dependency declaration.
pub fn dep_stem(filename: &str) -> Option<&str> {
    filename.strip_suffix(DEP_KIO_SUFFIX)
}

/// The stem of a `<local>.lock.kio` filename (the dependency's local
/// name), or `None` when the filename is not a dependency lock file.
pub fn lock_stem(filename: &str) -> Option<&str> {
    filename.strip_suffix(LOCK_KIO_SUFFIX)
}

/// Only declared packages have storage prefixes. A loose file named
/// `src/tax.kio` still declares `mod src/tax;`. Never guess the layout by
/// looking for a directory on disk: a caller can supply a closed source map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModuleLayout {
    Loose,
    Package,
}

pub(crate) const SRC: &str = "src";
pub(crate) const REMAPPED: &str = "deps/remapped";

impl ModuleLayout {
    pub(crate) fn from_manifest(present: bool) -> Self {
        if present { Self::Package } else { Self::Loose }
    }
}
