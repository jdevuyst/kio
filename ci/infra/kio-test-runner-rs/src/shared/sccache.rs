//! Only an actual sccache invocation needs a daemon outside compiler supervision.
use std::ffi::OsStr;
use std::process::{Command, Stdio};

fn sccache(program: &OsStr) -> bool {
    let bytes = program.as_encoded_bytes();
    let name = bytes
        .rsplit(|b| matches!(b, b'/' | b'\\'))
        .next()
        .unwrap_or_default();
    name.eq_ignore_ascii_case(b"sccache") || name.eq_ignore_ascii_case(b"sccache.exe")
}

pub fn probe(wrapper: &OsStr, target: &mut Command) -> Option<Command> {
    if !sccache(wrapper) {
        return None;
    }
    target.env("SCCACHE_IDLE_TIMEOUT", "0");
    let mut probe = Command::new(wrapper);
    probe
        .arg("--dist-status")
        .stdout(Stdio::null())
        .env("SCCACHE_IDLE_TIMEOUT", "0")
        .env_remove("KIO_CI_SCHEDULE_READINESS");
    Some(probe)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_only_complete_wrapper_names_on_either_platform() {
        for name in ["sccache", "/a dir/SCCACHE", r"C:\a dir\ScCache.Exe"] {
            assert!(sccache(OsStr::new(name)));
        }
        for name in ["sccache.bat", "my-sccache", "sccache/other", ""] {
            assert!(!sccache(OsStr::new(name)));
        }
    }
}
