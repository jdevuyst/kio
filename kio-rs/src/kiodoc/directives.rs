//! Kiodoc directive resolution and diagnostics.

pub use crate::doc_markup::directives::Directive;
use crate::doc_markup::generated::DirectiveKeyword;
use crate::span::Span;

/// An unknown directive keyword error — the keyword was not recognized.
/// This is a runner error (not a "term not found" error).
#[derive(Debug, Clone)]
pub struct UnknownDirective {
    /// The `@KEYWORD` text (without the `@`).
    pub keyword: String,
    /// The full term argument found after the keyword, or empty if
    /// the term was missing.
    pub term: String,
    /// Byte offset of the `` [`@KEYWORD …`] `` pattern.
    pub offset: u32,
}

/// An unresolved directive term — the keyword was recognized but the
/// `term` could not be resolved in the active scope.
#[derive(Debug, Clone)]
pub struct UnresolvedDirective {
    pub keyword: DirectiveKeyword,
    pub term: String,
    pub offset: u32,
}

pub fn scan_directives(text: &str) -> (Vec<Directive>, Vec<UnknownDirective>) {
    let mut directives = Vec::new();
    let mut unknown = Vec::new();
    crate::doc_markup::directives::visit_directives(
        text,
        |entry| directives.push(entry),
        |keyword, term, offset| {
            unknown.push(UnknownDirective {
                keyword: keyword.to_owned(),
                term,
                offset,
            })
        },
    );
    (directives, unknown)
}

// ---- Resolution wrappers ---------------------------------------------------

/// Check directive terms in `text` against a module scope, returning
/// one error per unresolved term, one per unknown keyword, and one
/// per `@type` directive against a type-level name.
///
/// `overrides` is the set of reference-link definition keys — keys
/// present there are skipped (same override semantics as intra-doc
/// refs, see [`super::refs::check_refs_in_module`]).
///
/// Returns `(unknown_keyword_errors, unresolved_term_errors,
/// type_level_errors)`.
pub fn check_directives_in_module(
    text: &str,
    scope: &super::refs::ModuleScope,
    overrides: &std::collections::HashSet<String>,
) -> (
    Vec<UnknownDirectiveError>,
    Vec<UnresolvedDirectiveError>,
    Vec<TypeLevelDirectiveError>,
) {
    let (dirs, unk) = scan_directives(text);
    let mut unknown_errs: Vec<UnknownDirectiveError> = unk
        .into_iter()
        .map(|u| UnknownDirectiveError {
            keyword: u.keyword,
            offset: u.offset,
        })
        .collect();
    let mut unresolved_errs: Vec<UnresolvedDirectiveError> = Vec::new();
    let mut type_level_errs: Vec<TypeLevelDirectiveError> = Vec::new();

    for d in dirs {
        // Override key is the full term, prefix-less.
        if overrides.contains(&d.term) {
            continue;
        }
        match super::refs::resolve_in_module(&d.term, scope) {
            super::refs::RefOutcome::Resolved | super::refs::RefOutcome::Overridden => {
                // A resolved `@type` term must name a value binding,
                // not a type-level name.
                if d.keyword == DirectiveKeyword::Type
                    && let Some(kind) = super::refs::type_level_kind_in_module(&d.term, scope)
                {
                    type_level_errs.push(TypeLevelDirectiveError {
                        term: d.term,
                        kind,
                        offset: d.offset,
                    });
                }
            }
            super::refs::RefOutcome::Unresolved => {
                unresolved_errs.push(UnresolvedDirectiveError {
                    keyword: d.keyword,
                    term: d.term,
                    offset: d.offset,
                });
            }
        }
    }
    // Sort all lists for deterministic output.
    unknown_errs.sort_by_key(|e| e.offset);
    unresolved_errs.sort_by_key(|e| e.offset);
    type_level_errs.sort_by_key(|e| e.offset);
    (unknown_errs, unresolved_errs, type_level_errs)
}

/// Check directive terms in `text` against a package scope.
/// Returns `(unknown_keyword_errors, unresolved_term_errors,
/// type_level_errors)`.
pub fn check_directives_in_package(
    text: &str,
    scope: &super::refs::PackageScope,
    overrides: &std::collections::HashSet<String>,
) -> (
    Vec<UnknownDirectiveError>,
    Vec<UnresolvedDirectiveError>,
    Vec<TypeLevelDirectiveError>,
) {
    let (dirs, unk) = scan_directives(text);
    let mut unknown_errs: Vec<UnknownDirectiveError> = unk
        .into_iter()
        .map(|u| UnknownDirectiveError {
            keyword: u.keyword,
            offset: u.offset,
        })
        .collect();
    let mut unresolved_errs: Vec<UnresolvedDirectiveError> = Vec::new();
    let mut type_level_errs: Vec<TypeLevelDirectiveError> = Vec::new();

    for d in dirs {
        if overrides.contains(&d.term) {
            continue;
        }
        match super::refs::resolve_in_package(&d.term, scope) {
            super::refs::RefOutcome::Resolved | super::refs::RefOutcome::Overridden => {
                if d.keyword == DirectiveKeyword::Type
                    && let Some(kind) = super::refs::type_level_kind_in_package(&d.term, scope)
                {
                    type_level_errs.push(TypeLevelDirectiveError {
                        term: d.term,
                        kind,
                        offset: d.offset,
                    });
                }
            }
            super::refs::RefOutcome::Unresolved => {
                unresolved_errs.push(UnresolvedDirectiveError {
                    keyword: d.keyword,
                    term: d.term,
                    offset: d.offset,
                });
            }
        }
    }
    unknown_errs.sort_by_key(|e| e.offset);
    unresolved_errs.sort_by_key(|e| e.offset);
    type_level_errs.sort_by_key(|e| e.offset);
    (unknown_errs, unresolved_errs, type_level_errs)
}

// ---- Error types -----------------------------------------------------------

/// An unknown directive keyword — `` [`@KEYWORD term`] `` where
/// `KEYWORD` is not in the recognized vocabulary.
#[derive(Debug, Clone)]
pub struct UnknownDirectiveError {
    /// The unrecognized keyword (without the `@`).
    pub keyword: String,
    /// Byte offset within the prose text block.
    pub offset: u32,
}

/// An unresolved directive term — the keyword was recognized but
/// `term` could not be found in the active scope.
#[derive(Debug, Clone)]
pub struct UnresolvedDirectiveError {
    pub keyword: DirectiveKeyword,
    pub term: String,
    pub offset: u32,
}

/// A `` [`@type term`] `` directive whose `term` resolves to a
/// type-level name (a type alias, nominal type, or host type).
/// A type-level name binds no value, so `@type`
/// against one is a Kiodoc contract error.
#[derive(Debug, Clone)]
pub struct TypeLevelDirectiveError {
    /// The type-level term `@type` was applied to.
    pub term: String,
    /// The kind of the type-level name — names the kind in the
    /// diagnostic.
    pub kind: super::refs::TypeLevelKind,
    /// Byte offset within the prose text block.
    pub offset: u32,
}

// ---- Diagnostics -----------------------------------------------------------

/// Format the "unknown directive keyword" message.
pub fn format_unknown_directive_message(keyword: &str) -> String {
    format!(
        "unknown Kiodoc directive `@{keyword}`: \
         expected `@signature`, `@source`, or `@type`"
    )
}

/// Format the "unresolved directive term" message. Consistent with the
/// unresolved intra-doc reference format from [`super::refs`].
pub fn format_unresolved_directive_message(
    keyword: DirectiveKeyword,
    term: &str,
    suggestion: Option<&str>,
) -> String {
    let base = format!(
        "unresolved `@{}` directive: `{}` is not in scope",
        keyword.as_str(),
        term
    );
    match suggestion {
        Some(s) => format!("{base}; did you mean `{s}`?"),
        None => base,
    }
}

/// Format the "`@type` on a type-level name" message. Names the kind
/// found and what `@type` expects.
pub fn format_type_level_directive_message(term: &str, kind: super::refs::TypeLevelKind) -> String {
    format!(
        "`{term}` is {}; `@type` expects a value binding (fn, host fn, exported fn)",
        kind.describe()
    )
}

/// Byte span for a directive, computed from a base offset plus the
/// directive's intra-text offset.
pub fn directive_span(base_offset: u32, directive_offset: u32) -> Span {
    Span::new(
        base_offset + directive_offset,
        base_offset + directive_offset,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_directive_separator_and_offsets() {
        let source = "é [`@type\t add `]; [`@unknown x`]; [`@type`]";
        let (known, unknown) = scan_directives(source);
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].keyword, DirectiveKeyword::Type);
        assert_eq!(known[0].term, "add");
        assert_eq!(known[0].offset as usize, source.find("[`@type\t").unwrap());
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0].keyword, "unknown");
        assert_eq!(unknown[0].term, "x");
        let (known, unknown) = scan_directives("[`@signature\u{a0}add`]");
        assert!(known.is_empty() && unknown.is_empty());
    }

    #[test]
    fn scan_signature_directive() {
        let (dirs, unk) = scan_directives("See [`@signature foo`] for details.");
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].keyword, DirectiveKeyword::Signature);
        assert_eq!(dirs[0].term, "foo");
        assert!(unk.is_empty());
    }

    #[test]
    fn directive_after_an_intra_doc_link_is_checked() {
        let text = "See [`linked`], [`@signature missing`].";
        let (directives, unknown) = scan_directives(text);
        assert!(unknown.is_empty());
        assert_eq!(directives.len(), 1);
        assert_eq!(directives[0].term, "missing");
        assert_eq!(
            directives[0].offset,
            text.find("[`@signature").unwrap() as u32
        );
    }

    #[test]
    fn inline_code_shields_directive_patterns() {
        let text = "`` [`@signature missing`] [`@unknown missing`] ``; [`@signature present`]";
        let (dirs, unknown) = scan_directives(text);
        assert!(unknown.is_empty(), "{unknown:?}");
        assert_eq!(dirs.len(), 1, "{dirs:?}");
        assert_eq!(dirs[0].term, "present");
        assert_eq!(
            dirs[0].offset,
            text.find("[`@signature present`]").unwrap() as u32
        );
    }

    #[test]
    fn scan_source_directive() {
        let (dirs, unk) = scan_directives("Code: [`@source bar.baz`].");
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].keyword, DirectiveKeyword::Source);
        assert_eq!(dirs[0].term, "bar.baz");
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_type_directive() {
        let (dirs, unk) = scan_directives("Type: [`@type foo`].");
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].keyword, DirectiveKeyword::Type);
        assert_eq!(dirs[0].term, "foo");
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_unknown_keyword() {
        let (dirs, unk) = scan_directives("[`@eval foo`]");
        assert!(dirs.is_empty());
        assert_eq!(unk.len(), 1);
        assert_eq!(unk[0].keyword, "eval");
        assert_eq!(unk[0].term, "foo");
    }

    #[test]
    fn scan_unknown_typo() {
        let (dirs, unk) = scan_directives("[`@signaure foo`]");
        assert!(dirs.is_empty());
        assert_eq!(unk.len(), 1);
        assert_eq!(unk[0].keyword, "signaure");
    }

    #[test]
    fn scan_plain_intraref_not_picked_up() {
        // Plain `` [`name`] `` without `@` should not be picked up as a
        // directive.
        let (dirs, unk) = scan_directives("[`foo`]");
        assert!(dirs.is_empty());
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_multiple_directives() {
        let text = "Use [`@signature f`] and [`@source g`].";
        let (dirs, unk) = scan_directives(text);
        assert_eq!(dirs.len(), 2);
        assert_eq!(dirs[0].keyword, DirectiveKeyword::Signature);
        assert_eq!(dirs[0].term, "f");
        assert_eq!(dirs[1].keyword, DirectiveKeyword::Source);
        assert_eq!(dirs[1].term, "g");
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_whitespace_trimmed_in_term() {
        let (dirs, _) = scan_directives("[`@signature   my_fn  `]");
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].term, "my_fn");
    }

    #[test]
    fn scan_tab_between_keyword_and_term() {
        let (dirs, _) = scan_directives("[`@signature\tmy_fn`]");
        assert_eq!(dirs.len(), 1);
        assert_eq!(dirs[0].term, "my_fn");
    }

    #[test]
    fn scan_inline_link_skipped() {
        // [`@signature foo`](url) is a Markdown inline link, not a directive.
        let (dirs, unk) = scan_directives("[`@signature foo`](http://example.com)");
        assert!(dirs.is_empty());
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_no_space_not_a_directive() {
        // `` [`@signature`] `` with no whitespace / term is not a
        // directive — the paren-free form requires `keyword term`.
        let (dirs, unk) = scan_directives("[`@signature`]");
        assert!(dirs.is_empty());
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_old_paren_form_not_a_directive() {
        // The pre-paren-free spelling `` [`@signature(foo)`] `` is no
        // longer a directive: there is no whitespace after the
        // keyword, so the scanner skips it.
        let (dirs, unk) = scan_directives("[`@signature(foo)`]");
        assert!(dirs.is_empty());
        assert!(unk.is_empty());
    }

    #[test]
    fn scan_whitespace_only_term_not_a_directive() {
        let (dirs, unk) = scan_directives("[`@signature   `]");
        assert!(dirs.is_empty());
        assert!(unk.is_empty());
    }

    #[test]
    fn format_unknown_message() {
        let msg = format_unknown_directive_message("eval");
        assert!(msg.contains("@eval"));
        assert!(msg.contains("@signature"));
        assert!(msg.contains("@source"));
        assert!(msg.contains("@type"));
    }

    #[test]
    fn format_unresolved_message_no_suggestion() {
        let msg = format_unresolved_directive_message(DirectiveKeyword::Signature, "foo", None);
        assert!(msg.contains("@signature"));
        assert!(msg.contains("`foo`"));
    }

    #[test]
    fn format_unresolved_message_with_suggestion() {
        let msg = format_unresolved_directive_message(DirectiveKeyword::Source, "fo", Some("foo"));
        assert!(msg.contains("did you mean `foo`"));
    }

    #[test]
    fn format_type_level_message_names_kind() {
        use super::super::refs::TypeLevelKind;
        let msg = format_type_level_directive_message("Cnf", TypeLevelKind::TypeAlias);
        assert!(msg.contains("`Cnf`"));
        assert!(msg.contains("type alias"));
        assert!(msg.contains("value binding"));
        // A compact named declaration introduces an ordinary type alias.
        let compact_msg = format_type_level_directive_message("Color", TypeLevelKind::Labels);
        assert!(compact_msg.contains("type alias"));
    }

    #[test]
    fn type_directive_against_value_binding_resolves() {
        let scope = super::super::refs::ModuleScope {
            top_level: vec!["compute".to_owned()],
            ..Default::default()
        };
        let (unk, unresolved, type_level) =
            check_directives_in_module("[`@type compute`]", &scope, &Default::default());
        assert!(unk.is_empty());
        assert!(unresolved.is_empty());
        assert!(type_level.is_empty());
    }

    #[test]
    fn type_directive_against_type_level_name_errors() {
        use super::super::refs::TypeLevelKind;
        let scope = super::super::refs::ModuleScope {
            top_level: vec!["Cnf".to_owned()],
            type_level: vec![("Cnf".to_owned(), TypeLevelKind::TypeAlias)],
            ..Default::default()
        };
        let (unk, unresolved, type_level) =
            check_directives_in_module("[`@type Cnf`]", &scope, &Default::default());
        assert!(unk.is_empty());
        assert!(unresolved.is_empty());
        assert_eq!(type_level.len(), 1);
        assert_eq!(type_level[0].term, "Cnf");
        assert_eq!(type_level[0].kind, TypeLevelKind::TypeAlias);
    }

    #[test]
    fn alias_directives_select_the_declaration_without_a_value_type() {
        let module =
            crate::pass::parser::parse("mod api; fn field() -> . { () } type Field = Original;")
                .unwrap();
        let scope = super::super::refs::module_scope_from_surface(&module);
        let text = "[`@signature Field`]. [`@source Field`]. [`@type Field`]. [`@type field`].";
        let (directives, unknown) = scan_directives(text);
        assert_eq!(directives.len(), 4);
        assert!(unknown.is_empty());
        let (unknown, unresolved, nonvalue) =
            check_directives_in_module(text, &scope, &Default::default());
        assert!(unknown.is_empty());
        assert!(unresolved.is_empty());
        assert_eq!(nonvalue.len(), 1);
        assert_eq!(nonvalue[0].term, "Field");
        assert_eq!(
            format_type_level_directive_message(&nonvalue[0].term, nonvalue[0].kind),
            "`Field` is a type alias; `@type` expects a value binding (fn, host fn, exported fn)"
        );
    }

    #[test]
    fn signature_directive_against_type_level_name_is_fine() {
        use super::super::refs::TypeLevelKind;
        // `@signature` on a type-level name is *not* an error — only
        // `@type` rejects type-level names.
        let scope = super::super::refs::ModuleScope {
            top_level: vec!["Cnf".to_owned()],
            type_level: vec![("Cnf".to_owned(), TypeLevelKind::TypeAlias)],
            ..Default::default()
        };
        let (unk, unresolved, type_level) =
            check_directives_in_module("[`@signature Cnf`]", &scope, &Default::default());
        assert!(unk.is_empty());
        assert!(unresolved.is_empty());
        assert!(type_level.is_empty());
    }
}
