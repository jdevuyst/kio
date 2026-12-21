//! Shared core for terminal and browser prompts.
//!
//! This module contains the command parser/dispatcher, session model,
//! expression-query and purity-check paths, and plain/string highlighter used
//! by both the terminal `kio repl` front end and the browser wasm wrapper.
//! Terminal concerns such as reedline, history, prompts, and automatic reload stay
//! in [`crate::repl`].

pub mod commands;
pub mod completion;
pub mod expr_query;
pub mod highlight;
mod operator_refs;
mod scratch;
pub use scratch::Prompt;
pub mod session;
