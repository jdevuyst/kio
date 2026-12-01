//! `@signature`, `@source`, and `@type` code-embedding directives for
//! Kiodoc.
//!
//! These directives embed live code into Kiodoc prose:
//!
//! - `` [`@signature term`] `` — resolves `term` in the active scope
//!   and, when rendered, inlines the item's pretty-printed declaration
//!   header. For `kio doc check`, validation only: the term must
//!   resolve.
//!
//! - `` [`@source term`] `` — resolves `term` in the active scope and,
//!   when rendered, block-promotes the item's full source (with its
//!   `///` doc-comment stripped). For `kio doc check`, validation
//!   only: the term must resolve.
//!
//! - `` [`@type term`] `` — resolves `term` in the active scope and,
//!   when rendered, inlines the *type of the named item's bound
//!   value*. For `kio doc check`, validation also checks that `term`
//!   names a value binding (`fn`, host fn, or exported fn): a
//!   type-level name (`type` / `labels` / `newtype`) binds no value and
//!   is a Kiodoc contract error.
//!
//! All three share the resolver from the `refs` module: the `term`
//! argument uses the same two-form name grammar (`simple-name` or
//! `qualified-path`) that `` [`name`] `` intra-doc links accept. The
//! keyword and the term are separated by one or more whitespace
//! characters — the same space-separated `KW term` argument shape the
//! `kio repl` meta-commands use; the two surfaces differ only by the
//! `@` / `:` sigil.
//!
//! Unknown directive keywords (e.g. `` [`@eval foo`] ``,
//! `` [`@signaure foo`] ``) are runner errors — they are not silently
//! ignored, which catches typos at the first opportunity.
//!
//! See [`specs/kiodoc.md`](../../../../specs/kiodoc.md)
//! § "Code-embedding directives" for the full contract.

use crate::doc_markup::generated::DirectiveKeyword;

/// One `` [`@KEYWORD term`] `` directive found in prose text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    /// The resolved directive keyword.
    pub keyword: DirectiveKeyword,
    /// The `term` argument after the keyword.
    pub term: String,
    /// Byte offset of the `` [`@KEYWORD term`] `` pattern within the
    /// prose text block it was found in (not the overall source file).
    pub offset: u32,
}

// ---- Scanner ----------------------------------------------------------------

/// Scan `text` for `` [`@KEYWORD term`] `` directive patterns.
///
/// Returns two lists:
/// - `directives`: fully-parsed, keyword-recognized directives.
/// - `unknown`: patterns whose keyword is not in the known vocabulary.
///   These are always runner errors and must be reported to the author.
///
/// A directive is `` [`@KEYWORD term`] `` — bracket, backtick, `@`,
/// an alphabetic keyword, one or more whitespace characters, the term
/// (trimmed, running to the closing backtick), then `` `] ``.
/// Patterns that look like directives but are structurally malformed
/// (no `@`, no whitespace after the keyword, no closing backtick,
/// etc.) are silently skipped — they do not match the scanner's
/// pattern and are treated as prose.
///
/// The scanner is text-local and does not identify fences. Document-level
/// callers pass text through [`super::parse::blank_fences`] first.
pub(crate) fn visit_directives(
    text: &str,
    mut known: impl FnMut(Directive),
    mut unknown: impl FnMut(&str, String, u32),
) {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        if let Some(end) = crate::doc_markup::lexical::inline_literal_end(text, i) {
            i = end;
            continue;
        }
        // Look for `[`.
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        let bracket_start = i;
        i += 1;
        // Must be followed by a backtick.
        if i >= len || bytes[i] != b'`' {
            continue;
        }
        i += 1;
        // Must be followed by `@`.
        if i >= len || bytes[i] != b'@' {
            // Not a directive; rewind to let the ref scanner pick up
            // a plain `` [`name`] `` if applicable. We just skip past
            // the `[` — the ref scanner is separate.
            continue;
        }
        let at_pos = i;
        i += 1; // consume `@`

        // Scan the keyword: letters only.
        let kw_start = i;
        while i < len && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let kw_end = i;
        let keyword_str = &text[kw_start..kw_end];

        if keyword_str.is_empty() {
            // `[`@`] with no keyword — not a directive pattern.
            i = at_pos + 1;
            continue;
        }

        // Must be followed by at least one whitespace character —
        // this separates the keyword from the term.
        if i >= len || (bytes[i] != b' ' && bytes[i] != b'\t') {
            // `[`@KEYWORD…`]` with no space after the keyword — not a
            // directive pattern.
            continue;
        }
        // Consume the run of separating whitespace.
        while i < len && (bytes[i] == b' ' || bytes[i] == b'\t') {
            i += 1;
        }

        // Scan the term to the closing backtick, allowing any
        // characters except newline and `]`.
        let arg_start = i;
        while i < len && bytes[i] != b'`' && bytes[i] != b']' && bytes[i] != b'\n' {
            i += 1;
        }
        if i >= len || bytes[i] != b'`' {
            // No closing backtick — not a directive pattern.
            continue;
        }
        let arg_end = i;
        i += 1; // consume the closing backtick

        // Must be followed by `]`.
        if i >= len || bytes[i] != b']' {
            continue;
        }
        i += 1;

        let term = text[arg_start..arg_end].trim().to_owned();
        if term.is_empty() {
            // `` [`@KEYWORD   `] `` — whitespace but no term. Not a
            // directive pattern.
            continue;
        }

        // Skip if followed by `(` or `[` — those are standard Markdown
        // inline/reference links that just happen to start with
        // `` [`@... ``.
        let peek = text[i..].trim_start();
        if peek.starts_with('(') || peek.starts_with('[') {
            continue;
        }

        let offset = bracket_start as u32;

        match DirectiveKeyword::parse(keyword_str) {
            Some(keyword) => {
                known(Directive {
                    keyword,
                    term,
                    offset,
                });
            }
            None => {
                unknown(keyword_str, term, offset);
            }
        }
    }
}
