//! Serde transport for paths whose native spelling must survive a round trip.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

pub(crate) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    #[cfg(any(unix, windows))]
    if !serializer.is_human_readable() || path.to_str().is_none() {
        return path.as_os_str().serialize(serializer);
    }
    path.serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    #[cfg(any(unix, windows))]
    {
        use std::ffi::OsString;

        if !deserializer.is_human_readable() {
            return OsString::deserialize(deserializer).map(PathBuf::from);
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum ReadablePath {
            Unicode(PathBuf),
            Native(OsString),
        }

        ReadablePath::deserialize(deserializer).map(|path| match path {
            ReadablePath::Unicode(path) => path,
            ReadablePath::Native(path) => PathBuf::from(path),
        })
    }
    #[cfg(not(any(unix, windows)))]
    PathBuf::deserialize(deserializer)
}
