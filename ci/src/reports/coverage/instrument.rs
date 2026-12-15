//! Treat show-env as data. Build instrumentation belongs only to the Cargo
//! invocations that compile the subject and its library tests.
use std::{collections::BTreeMap, path::Path, process::Command};

const FLAGS: [&str; 2] = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"];
const PROFILE: &str = "LLVM_PROFILE_FILE";
const TARGET: &str = "CARGO_LLVM_COV_TARGET_DIR";
const MARKERS: [&str; 2] = ["CARGO_LLVM_COV", "CARGO_LLVM_COV_SHOW_ENV"];

pub(crate) fn clear(cmd: &mut Command) {
    for name in FLAGS.into_iter().chain(MARKERS).chain([
        PROFILE,
        TARGET,
        "RUSTDOCFLAGS",
        "CARGO_ENCODED_RUSTDOCFLAGS",
        "CARGO_TARGET_DIR",
    ]) {
        cmd.env_remove(name);
    }
}

pub(crate) struct Instrument(BTreeMap<String, String>);

impl Instrument {
    pub(crate) fn parse(stdout: &str, target: &Path) -> Result<Self, String> {
        let mut settings = BTreeMap::new();
        for line in stdout.lines() {
            let (name, value) = line
                .strip_prefix("export ")
                .and_then(|s| s.split_once('='))
                .ok_or("expected a cargo llvm-cov export")?;
            if !FLAGS.contains(&name)
                && !MARKERS.contains(&name)
                && ![PROFILE, TARGET].contains(&name)
            {
                return Err(format!("unexpected cargo llvm-cov export {name:?}"));
            }
            let raw =
                if let Some(value) = value.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
                    value
                } else {
                    value
                };
            if raw.is_empty()
                || raw.contains(['\'', '\0'])
                || settings.insert(name.to_owned(), raw.to_owned()).is_some()
            {
                return Err(format!("duplicate or invalid cargo llvm-cov export {name}"));
            }
        }
        let mut flags = FLAGS.iter().filter_map(|&key| settings.get(key));
        if !flags.next().is_some_and(|s| {
            s.split([' ', '\x1f'])
                .any(|v| v == "instrument-coverage" || v == "-Cinstrument-coverage")
        }) || flags.next().is_some()
        {
            return Err("expected exactly one instrumented Rust flag family".into());
        }
        if !settings
            .get(TARGET)
            .is_some_and(|path| Path::new(path) == target)
            || !settings.get(PROFILE).is_some_and(|path| {
                Path::new(path).parent() == Some(target) && path.ends_with(".profraw")
            })
        {
            return Err("coverage target or profile escaped the isolated build directory".into());
        }
        Ok(Self(settings))
    }

    pub(super) fn apply(&self, cmd: &mut Command) {
        cmd.envs(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolate_compiler_flags_and_profile_directories() {
        let target = Path::new("run with spaces");
        let example = "export RUSTFLAGS='-C instrument-coverage --cfg=coverage'\nexport LLVM_PROFILE_FILE='run with spaces/kio-%m.profraw'\nexport CARGO_LLVM_COV_TARGET_DIR='run with spaces'\nexport CARGO_LLVM_COV=1\n";
        let valid = |s: &str| Instrument::parse(s, target).is_ok();
        assert!(valid(example));
        assert!(valid(
            &example
                .replace("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")
                .replace("-C ", "-C\x1f")
                .replace("\n", "\r\n")
        ));
        for change in [
            example.replace("instrument-coverage", "other"),
            example.replace("spaces/kio-", "spaces/../kio-"),
            example.replace("TARGET_DIR='run", "TARGET_DIR='other"),
            format!("{example}export PATH=other\n"),
            format!("{example}export CARGO_ENCODED_RUSTFLAGS='-C instrument-coverage'\n"),
            format!("{example}{example}"),
        ] {
            assert!(!valid(&change), "{change}");
        }
    }
}
