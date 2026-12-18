//! Compiler build products owned by CI. Other Cargo targets are personal.
use std::path::{Path, PathBuf};

pub(crate) const TARGET: &str = "target/kio-corpus-tools/compilers";

// These two targets were created separately before the frontends shared a build.
pub(crate) const TEST_TARGETS: [&str; 3] = [
    TARGET,
    "target/kio-corpus-tools/kio-lsp-cli",
    "target/kio-corpus-tools/kio-prime",
];

pub(crate) fn executable(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
