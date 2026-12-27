//! Subcommand handlers for the `kio` and `kio-prime` binaries.
//!
//! Each child module here is the implementation of one `kio
//! <subcommand>`. The top-level [`crate::run`] dispatcher matches
//! the argv head and calls into the matching module's `run`.

pub(crate) mod atomic_write;
pub mod build;
pub(crate) mod build_timing;
pub mod cache;
pub mod check;
pub(crate) mod clean;
pub(crate) mod compilation_warnings;
pub mod completions;
pub(crate) mod config;
pub mod debug;
pub mod dep;
pub mod fmt;
pub(crate) mod grammar;
pub mod init;
pub(crate) mod linger;
pub mod module_selector;
pub(crate) mod output_check;
pub mod package_fanout;
pub(crate) mod progress;
mod prompt;
#[cfg(feature = "lsp")]
pub(crate) mod query;
#[cfg(feature = "repl")]
pub(crate) mod view;

pub mod sig;

#[cfg(feature = "surface")]
pub mod test;
