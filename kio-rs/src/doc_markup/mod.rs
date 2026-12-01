//! Shared source-neutral documentation syntax and inert presentation.

#[cfg(feature = "cli")]
pub mod attrs;
#[cfg(feature = "cli")]
pub mod directives;
#[cfg(feature = "cli")]
pub mod parse;
#[cfg(feature = "cli")]
pub mod refs;

pub(crate) mod blocks;
pub(crate) mod editor;
pub(crate) mod fences;
pub(crate) mod generated;
pub(crate) mod lexical;
pub(crate) mod rewrite;

pub(crate) mod source;

/// Native presentation falls back to literal text for deeper authored nesting.
pub(crate) const MAX_RENDER_DEPTH: usize = 64;
