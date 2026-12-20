//! User-wide locations. Package output and package-local caches have their
//! own explicit paths in the package configuration.
use std::path::PathBuf;

fn kio_dir(base: Option<PathBuf>) -> Option<PathBuf> {
    base.filter(|p| p.is_absolute()).map(|p| p.join("kio"))
}

pub(crate) fn settings() -> Option<PathBuf> {
    kio_dir(dirs::config_dir()).map(|dir| dir.join("settings.toml"))
}

#[cfg(feature = "repl")]
pub(crate) fn history() -> Option<PathBuf> {
    kio_dir(dirs::data_local_dir()).map(|dir| dir.join("history"))
}

pub(crate) fn cache() -> Option<PathBuf> {
    cache_root(
        std::env::var_os("KIO_CACHE_HOME").map(PathBuf::from),
        dirs::cache_dir,
    )
}

fn cache_root(
    explicit: Option<PathBuf>,
    platform: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    explicit
        .filter(|p| p.is_absolute())
        .or_else(|| kio_dir(platform()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_override_is_already_the_kio_root() {
        let root = std::env::temp_dir().join("downloads");
        assert_eq!(
            cache_root(Some(root.clone()), || unreachable!()),
            Some(root)
        );
    }

    #[test]
    fn platform_bases_are_scoped_and_never_relative_to_the_project() {
        let base = std::env::temp_dir();
        for explicit in [None, Some("relative".into())] {
            assert_eq!(
                cache_root(explicit.clone(), || Some(base.clone())),
                Some(base.join("kio"))
            );
            assert_eq!(cache_root(explicit, || None), None);
        }
        assert_eq!(kio_dir(Some("relative".into())), None);
        assert_eq!(kio_dir(None), None);
    }

    #[test]
    fn settings_are_configuration_and_history_is_persistent_data() {
        assert_eq!(
            settings(),
            kio_dir(dirs::config_dir()).map(|d| d.join("settings.toml"))
        );
        #[cfg(feature = "repl")]
        assert_eq!(
            history(),
            kio_dir(dirs::data_local_dir()).map(|d| d.join("history"))
        );
    }
}
