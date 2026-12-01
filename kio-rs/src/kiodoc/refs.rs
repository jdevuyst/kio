//! Documentation reference checking and diagnostics.

pub use crate::doc_markup::refs::*;

use crate::span::Span;

/// An unresolved intra-doc reference — one that should produce a
/// diagnostic.
#[derive(Debug, Clone)]
pub struct UnresolvedRef {
    pub name: String,
    /// Byte offset of the whole `` [`name`] `` pattern within the
    /// prose text block it was found in.
    pub offset: u32,
}

/// Resolution scope for `.md` files. The `.md` file is associated with
/// a package; the scope is the package boundary.
#[derive(Debug, Default)]
pub struct PackageScope {
    /// Declaration selectors forming the package boundary, gathered from
    /// bridged modules. All are valid in-scope names for `.md` prose.
    pub exported_names: Vec<String>,
    /// Module path segments that the package declares (e.g. for a
    /// module `pkg.util`, "util" is a valid segment after "pkg").
    pub module_segments: Vec<String>,
    /// Exported declaration selectors without a bound-value type, paired
    /// with the kind reported by the `` [`@type term`] `` directive.
    pub type_level: Vec<(String, TypeLevelKind)>,
}

/// Check whether `name` is in scope in a package, given the
/// pre-collected [`PackageScope`]. Returns the resolution outcome.
///
/// This is the resolution rule for `[`name`]` inside a `.md`
/// file: exported names and module segments are valid references.
pub fn resolve_in_package(name: &str, scope: &PackageScope) -> RefOutcome {
    if scope.exported_names.iter().any(|n| n == name) {
        return RefOutcome::Resolved;
    }

    // Qualified path: accept if the leading segment is a known module segment.
    // The module-path part uses `/` separators and reaches its item with `.`, so
    // the leading segment ends at the first `/` or `.`.
    if let Some(sep) = name.find(['/', '.']) {
        let prefix = &name[..sep];
        if scope.module_segments.iter().any(|s| s == prefix) {
            return RefOutcome::Resolved;
        }
        // Multi-segment path from an unknown prefix: accept it
        // optimistically. The standalone `kio doc` walker cannot
        // resolve references outside the documented package.
        if looks_like_qualified_path(name) {
            return RefOutcome::Resolved;
        }
        return RefOutcome::Unresolved;
    }

    RefOutcome::Unresolved
}

/// The kind of `name` if it selects a declaration without a bound-value
/// type in this module scope. The `` [`@type term`] `` directive rejects it.
///
/// A qualified path is never type-level here — it cannot be resolved
/// to a concrete declaration without the full package graph, so the
/// `@type` checker treats it optimistically.
pub fn type_level_kind_in_module(name: &str, scope: &ModuleScope) -> Option<TypeLevelKind> {
    if name.contains('.') {
        return None;
    }
    scope
        .type_level
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, k)| *k)
}

/// The kind of `name` if it selects an exported declaration without a
/// bound-value type. Qualified paths retain the module form's treatment.
pub fn type_level_kind_in_package(name: &str, scope: &PackageScope) -> Option<TypeLevelKind> {
    if name.contains('.') {
        return None;
    }
    scope
        .type_level
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, k)| *k)
}

/// One failed reference check, carrying the name and the source offset
/// within the prose text block.
#[derive(Debug, Clone)]
pub struct RefError {
    /// The name that could not be resolved.
    pub name: String,
    /// Byte offset of the `` [`name`] `` form within the prose text
    /// block it was found in.
    pub offset: u32,
}

/// Validate all `` [`name`] `` references in `text` against a
/// module scope, returning one error per unresolved reference.
///
/// `overrides` is the set of reference-link definition keys collected
/// from the same document — those keys are skipped.
///
/// Span is a base offset added to each error's `offset` so callers
/// can map errors back into the overall source file.
pub fn check_refs_in_module(
    text: &str,
    scope: &ModuleScope,
    overrides: &std::collections::HashSet<String>,
) -> Vec<RefError> {
    let refs = scan_refs(text);
    let mut errors = Vec::new();
    for r in refs {
        if overrides.contains(&r.name) {
            continue;
        }
        match resolve_in_module(&r.name, scope) {
            RefOutcome::Resolved | RefOutcome::Overridden => {}
            RefOutcome::Unresolved => errors.push(RefError {
                name: r.name,
                offset: r.offset,
            }),
        }
    }
    errors
}

/// Validate all `` [`name`] `` references in `text` against a package
/// scope, returning one error per unresolved reference.
pub fn check_refs_in_package(
    text: &str,
    scope: &PackageScope,
    overrides: &std::collections::HashSet<String>,
) -> Vec<RefError> {
    let refs = scan_refs(text);
    let mut errors = Vec::new();
    for r in refs {
        if overrides.contains(&r.name) {
            continue;
        }
        match resolve_in_package(&r.name, scope) {
            RefOutcome::Resolved | RefOutcome::Overridden => {}
            RefOutcome::Unresolved => errors.push(RefError {
                name: r.name,
                offset: r.offset,
            }),
        }
    }
    errors
}

/// Query aliases select a declaration without replacing its canonical identity.
pub(crate) fn documented_entry_matches_reference(
    entry: &crate::doc_entry::DocEntry<'_>,
    name: &str,
) -> bool {
    entry.name() == name
        || matches!(entry, crate::doc_entry::DocEntry::Op(op, _)
            if operator_token_name(op).as_deref() == Some(name))
}

/// Package-page names come only from exact public declarations and public roles.
pub fn module_scope_from_surface_for_boundary(
    module: &crate::ast::Module<crate::ast::Surface>,
) -> ModuleScope {
    use crate::doc_entry::DocEntry;
    let mut scope = ModuleScope::default();
    for entry in crate::doc_entry::exported_documented_items_module(module) {
        scope.top_level.push(entry.name().to_owned());
        if let DocEntry::Op(op, _) = &entry
            && let Some(name) = operator_token_name(op)
        {
            scope.top_level.push(name);
        }
        let kind = match &entry {
            DocEntry::TypeAlias(_, _) => Some(TypeLevelKind::TypeAlias),
            DocEntry::Newtype(_, _) | DocEntry::LabelNominal { .. } => Some(TypeLevelKind::Newtype),
            DocEntry::Labels(_, _, _) => Some(TypeLevelKind::Labels),
            DocEntry::HostType(_) => Some(TypeLevelKind::HostType),
            DocEntry::Fn(_)
            | DocEntry::RecFn(_)
            | DocEntry::LiteralAlias(_)
            | DocEntry::Op(_, _)
            | DocEntry::VariadicOperator(_, _)
            | DocEntry::Macro(_)
            | DocEntry::HostFn(_) => None,
        };
        if let Some(kind) = kind {
            scope.type_level.push((entry.name().to_owned(), kind));
        }
        match entry {
            DocEntry::Newtype(newtype, _) => {
                if newtype.constructor.vis.is_exported() {
                    scope
                        .top_level
                        .push(format!("{}.{}", newtype.name, newtype.constructor.name));
                }
                if newtype.projector.vis.is_exported() {
                    scope
                        .top_level
                        .push(format!("{}.{}", newtype.name, newtype.projector.name));
                }
            }
            DocEntry::Labels(labels, _, _) => {
                if let Some(entry) = crate::ast::named_labels_identity_alias_entry(labels) {
                    add_compact_member_names(
                        &mut scope,
                        entry,
                        labels.type_alias_name.as_ref().unwrap(),
                        true,
                    );
                }
            }
            DocEntry::LabelNominal { entry, .. } => {
                add_compact_member_names(&mut scope, entry, &entry.name, true);
            }
            _ => {}
        }
    }
    scope
}

/// Build a [`PackageScope`] from a parsed package file. The package
/// file now carries only the `bridge { … }` glob list — it names no
/// declarations — so the only scope it contributes is the package's
/// declared module segments. The host contract surface lives in the
/// bridged modules.
pub fn package_scope_from_package_file(
    _package_file: &crate::ast::PackageFile<crate::ast::Surface>,
    module_path_segments: &[&str],
) -> PackageScope {
    let mut scope = PackageScope::default();

    // Module segments from the package's declared modules.
    for seg in module_path_segments {
        scope.module_segments.push((*seg).to_owned());
    }

    scope
}

/// Format the "unresolved intra-doc reference" message consistent with
/// the spec contract:
/// - Names the file and line of the unresolved reference.
/// - States what the resolver tried and why it failed.
///
/// `file_display` is the human-readable path for the error message.
/// `line` is the 1-based line number of the reference in its source context.
/// `name` is the payload of the unresolved `` [`name`] `` form.
/// `suggestion` is an optional close-name suggestion (edit-distance 1).
pub fn format_unresolved_ref_message(name: &str, suggestion: Option<&str>) -> String {
    let base = format!("unresolved intra-doc reference: `{name}` is not in scope");
    match suggestion {
        Some(s) => format!("{base}; did you mean `{s}`?"),
        None => base,
    }
}

/// Find the closest name in `candidates` to `name` by edit distance,
/// if within threshold 2. Returns `None` if no candidate is within
/// the threshold.
pub fn closest_name<'a>(name: &str, candidates: &'a [String]) -> Option<&'a str> {
    let mut best: Option<(&str, usize)> = None;
    for candidate in candidates {
        let dist = edit_distance(name, candidate.as_str());
        if dist <= 2 {
            match best {
                None => best = Some((candidate.as_str(), dist)),
                Some((_, prev)) if dist < prev => best = Some((candidate.as_str(), dist)),
                _ => {}
            }
        }
    }
    best.map(|(s, _)| s)
}

/// Compute the edit distance between two strings (Levenshtein).
/// Used for "did you mean" suggestions.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let n = a.len();
    let m = b.len();
    if n == 0 {
        return m;
    }
    if m == 0 {
        return n;
    }
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    #[allow(clippy::needless_range_loop)]
    for i in 0..=n {
        dp[i][0] = i;
    }
    #[allow(clippy::needless_range_loop)]
    for j in 0..=m {
        dp[0][j] = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    dp[n][m]
}

/// Byte span for a reference, computed from a base offset plus the
/// ref's intra-text offset. Used to map errors back into the source.
pub fn ref_span(base_offset: u32, ref_offset: u32) -> Span {
    Span::new(base_offset + ref_offset, base_offset + ref_offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selective_operator_references_keep_grammar_and_token_aliases_only() {
        let module =
            crate::pass::parser::parse("mod app; import provider {op _ + _; op ! _}").unwrap();
        let scope = module_scope_from_surface(&module);
        assert!(
            check_refs_in_module(
                "[`+`], [`op _ + _`], [`!`], [`op ! _`]",
                &scope,
                &Default::default()
            )
            .is_empty()
        );
        let errors = check_refs_in_module(
            "[`pair`], [`identity`], [`-`], [`op _ - _`]",
            &scope,
            &Default::default(),
        );
        assert_eq!(
            errors
                .iter()
                .map(|error| error.name.as_str())
                .collect::<Vec<_>>(),
            ["pair", "identity", "-", "op _ - _"]
        );
    }

    #[test]
    fn compatibility_override_definition_keys() {
        let source = "  [ é ] : docs/[`add`]\n[`code`]: ignored\n[empty] nope\n\t[other]: url\n```text\n[fenced]: url\n```\n";
        assert_eq!(
            collect_ref_overrides(source),
            std::collections::HashSet::from(["é".to_owned(), "other".to_owned()])
        );
    }

    #[test]
    fn scan_simple_ref() {
        let refs = scan_refs("See [`foo`] for details.");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "foo");
    }

    #[test]
    fn inline_code_shields_reference_patterns() {
        for literal in [
            "`[` or `]`",
            "`[` but no `]`",
            "`*[` pairs with `]*`",
            "`` [`missing`] ``",
            "``` [`missing`] `` still code ```",
            "`` quoted\n[`missing`] ``",
        ] {
            let text = format!("λ {literal}; see [`present`].");
            assert_eq!(
                scan_refs(&text),
                vec![IntraRef {
                    name: "present".to_owned(),
                    offset: text.find("[`present`]").unwrap() as u32,
                }],
                "{text}"
            );
        }
    }

    #[test]
    fn unmatched_backtick_runs_do_not_hide_references() {
        for text in [
            "`` unmatched [`present`]",
            "`` unmatched\n\n[`present`]; ``",
        ] {
            let refs = scan_refs(text);
            assert_eq!(refs.len(), 1, "{text}: {refs:?}");
            assert_eq!(refs[0].name, "present");
        }
    }

    #[test]
    fn inline_code_stops_before_markdown_blocks() {
        for block in [
            "# [`missing`]",
            "---\n[`missing`]",
            "<aside>\n[`missing`]",
            "> [`missing`]",
            "- [`missing`]",
            "1. [`missing`]",
        ] {
            let text = format!("` unmatched\n{block}\n`");
            let refs = scan_refs(&text);
            assert_eq!(refs.len(), 1, "{text}: {refs:?}");
            assert_eq!(refs[0].name, "missing");
        }
        let refs = scan_refs("# ` unmatched\n[`missing`]\n`");
        assert_eq!(refs.len(), 1, "{refs:?}");
        assert_eq!(refs[0].name, "missing");
        assert!(scan_refs("`` ordinary\n[`literal`] code ``").is_empty());
    }

    #[test]
    fn escaped_backticks_and_brackets_remain_literal() {
        assert_eq!(scan_refs(r"\` prose [`present`]")[0].name, "present");
        assert!(scan_refs(r"\[`missing`]").is_empty());
        assert!(scan_refs(r"\\`[` or `]`").is_empty());
    }

    #[test]
    fn scan_qualified_ref() {
        let refs = scan_refs("Use [`pkg.mod.foo`] here.");
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].name, "pkg.mod.foo");
    }

    #[test]
    fn scan_no_backtick_skipped() {
        let refs = scan_refs("This [foo] is plain Markdown.");
        assert!(refs.is_empty(), "plain [name] should not be a ref");
    }

    #[test]
    fn scan_multiple_refs() {
        let refs = scan_refs("See [`foo`] and [`bar`].");
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].name, "foo");
        assert_eq!(refs[1].name, "bar");
    }

    #[test]
    fn scan_skip_inline_link() {
        // [`name`](url) is an inline Markdown link, not an intra-doc ref.
        let refs = scan_refs("[`foo`](http://example.com)");
        assert!(refs.is_empty());
    }

    #[test]
    fn scan_skip_ref_link_use() {
        // [`name`][key] is a Markdown reference link use, not an intra-doc ref.
        let refs = scan_refs("[`foo`][bar]");
        assert!(refs.is_empty());
    }

    #[test]
    fn scan_skip_directive_at_prefix() {
        // [`@signature foo`] starts with `@` — it's a directive, not an
        // intra-doc ref. The ref scanner must not pick it up.
        let refs = scan_refs("[`@signature foo`]");
        assert!(
            refs.is_empty(),
            "directive patterns must not be picked up by ref scanner"
        );

        let refs = scan_refs("[`@source bar.baz`]");
        assert!(
            refs.is_empty(),
            "directive patterns must not be picked up by ref scanner"
        );

        let refs = scan_refs("[`@type foo`]");
        assert!(
            refs.is_empty(),
            "directive patterns must not be picked up by ref scanner"
        );

        let refs = scan_refs("[`@unknown x`]");
        assert!(
            refs.is_empty(),
            "unknown directive patterns also skipped by ref scanner"
        );
    }

    #[test]
    fn collect_overrides_basic() {
        let overrides = collect_ref_overrides("[foo]: https://example.com\n[bar]: something\n");
        assert!(overrides.contains("foo"));
        assert!(overrides.contains("bar"));
    }

    #[test]
    fn collect_overrides_does_not_collect_backtick_refs() {
        // A `` [`name`] `` at the start of a line is not an override.
        let overrides = collect_ref_overrides("[`foo`] is a reference\n");
        assert!(!overrides.contains("`foo`"));
        assert!(!overrides.contains("foo"));
    }

    #[test]
    fn collect_overrides_ignores_visible_and_hidden_fences() {
        let text = "[prose]: /ok\n```markdown\n[visible]: /no\n```\n<!--text\n[hidden]: /no\n-->\n";
        let overrides = collect_ref_overrides(text);
        assert!(overrides.contains("prose"));
        assert!(!overrides.contains("visible"));
        assert!(!overrides.contains("hidden"));
    }

    #[test]
    fn resolve_in_module_top_level() {
        let scope = ModuleScope {
            top_level: vec!["my_fn".to_owned()],
            ..Default::default()
        };
        assert_eq!(resolve_in_module("my_fn", &scope), RefOutcome::Resolved);
    }

    #[test]
    fn alias_selectors_keep_visibility_and_nonvalue_identity() {
        let module = crate::pass::parser::parse(concat!(
            "mod pkg/api; pub fn field() -> . { () } ",
            "pub type Field = Original; type Hidden = Original;",
        ))
        .unwrap();
        let local = module_scope_from_surface(&module);
        let boundary = module_scope_from_surface_for_boundary(&module);
        for scope in [&local, &boundary] {
            assert_eq!(resolve_in_module("field", scope), RefOutcome::Resolved);
            assert_eq!(resolve_in_module("Field", scope), RefOutcome::Resolved);
            assert_eq!(resolve_in_module("{field}", scope), RefOutcome::Unresolved);
            assert_eq!(type_level_kind_in_module("field", scope), None);
            assert_eq!(
                type_level_kind_in_module("Field", scope),
                Some(TypeLevelKind::TypeAlias)
            );
        }
        assert_eq!(resolve_in_module("Hidden", &local), RefOutcome::Resolved);
        assert_eq!(
            resolve_in_module("Hidden", &boundary),
            RefOutcome::Unresolved
        );
        assert_eq!(resolve_in_module("hidden", &local), RefOutcome::Unresolved);
        let consumer =
            crate::pass::parser::parse("mod pkg/main; import pkg/api {type Field}").unwrap();
        assert_eq!(
            resolve_in_module("Field", &module_scope_from_surface(&consumer)),
            RefOutcome::Resolved
        );
        for name in ["pkg/api.Field", "pkg/api.Field.mk", "pkg/api.Field.get"] {
            assert!(looks_like_qualified_path(name), "{name}");
            assert_eq!(
                resolve_in_module(name, &local),
                RefOutcome::Resolved,
                "{name}"
            );
        }
        for invalid in [
            "pkg/api.{field}",
            "pkg/api.{}",
            "pkg/api.{a.b}",
            "pkg/api.{{field}}",
        ] {
            assert!(!looks_like_qualified_path(invalid), "{invalid}");
            assert_eq!(
                resolve_in_module(invalid, &local),
                RefOutcome::Unresolved,
                "{invalid}"
            );
        }
    }

    #[test]
    fn module_scope_indexes_each_nominal_declaration_once() {
        let module = crate::pass::parser::parse(
            "mod x; type { Field: .; } type Row = Field & { Other: .; };",
        )
        .expect("parse compact declarations");
        let scope = module_scope_from_surface(&module);
        assert_eq!(
            scope
                .top_level
                .iter()
                .filter(|name| name.as_str() == "field")
                .count(),
            0
        );
        assert_eq!(
            scope
                .top_level
                .iter()
                .filter(|name| *name == "Field")
                .count(),
            1
        );
        for name in ["Field", "Other"] {
            assert_eq!(resolve_in_module(name, &scope), RefOutcome::Resolved);
            assert_eq!(
                type_level_kind_in_module(name, &scope),
                Some(TypeLevelKind::Newtype)
            );
        }
        assert_eq!(type_level_kind_in_module("field", &scope), None);
        assert_eq!(
            type_level_kind_in_module("Row", &scope),
            Some(TypeLevelKind::Labels)
        );
    }

    #[test]
    fn nominal_scope_uses_only_local_declarations_and_exact_visibility() {
        let module = crate::pass::parser::parse(
            "mod pkg/main; import pkg/other {type Imported} type { Local: .; } pub(pkg) type { Scoped: .; } pub type Public = { Exported: .; }; type { Explicit: . { mk; get; }; }",
        )
        .unwrap();
        let local = module_scope_from_surface(&module);
        for name in ["Local", "Scoped", "Exported", "Explicit"] {
            assert_eq!(
                type_level_kind_in_module(name, &local),
                Some(TypeLevelKind::Newtype)
            );
        }
        assert_eq!(resolve_in_module("Imported", &local), RefOutcome::Resolved);
        assert_eq!(
            resolve_in_module("imported", &local),
            RefOutcome::Unresolved
        );

        let boundary = module_scope_from_surface_for_boundary(&module);
        assert_eq!(
            resolve_in_module("Exported", &boundary),
            RefOutcome::Resolved
        );
        for name in ["Local", "Scoped", "Imported"] {
            assert_eq!(resolve_in_module(name, &boundary), RefOutcome::Unresolved);
        }
    }

    #[test]
    fn nominal_scope_does_not_duplicate_an_alias_head() {
        // Scope extraction precedes duplicate-declaration validation; it must
        // not manufacture a second kind for the same written alias name.
        let module = crate::pass::parser::parse("mod x; type Field = { Field: .; };").unwrap();
        let scope = module_scope_from_surface(&module);
        let kinds = scope
            .type_level
            .iter()
            .filter(|(name, _)| name == "Field")
            .collect::<Vec<_>>();
        assert_eq!(kinds, [&("Field".to_owned(), TypeLevelKind::Labels)]);
    }

    #[test]
    fn boundary_roles_require_both_owner_and_role_public_visibility() {
        for outer in ["", "pub(api) ", "pub "] {
            for constructor in ["", "pub(api) ", "pub "] {
                for projector in ["", "pub(api) ", "pub "] {
                    let module = crate::pass::parser::parse(&format!(
                        "mod api; {outer}type {{ Box: . {{ {constructor}mk; {projector}get; }}; }}"
                    ))
                    .unwrap();
                    let local = module_scope_from_surface(&module);
                    let public = module_scope_from_surface_for_boundary(&module);
                    for name in ["Box", "Box.mk", "Box.get"] {
                        assert_eq!(resolve_in_module(name, &local), RefOutcome::Resolved);
                    }
                    for (name, visible) in [
                        ("Box", outer == "pub "),
                        ("Box.mk", outer == "pub " && constructor == "pub "),
                        ("Box.get", outer == "pub " && projector == "pub "),
                    ] {
                        assert_eq!(
                            public.top_level.iter().any(|selected| selected == name),
                            visible,
                            "{outer}/{constructor}/{projector}: {name}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn compact_nominal_members_keep_each_explicit_visibility() {
        let module = crate::pass::parser::parse(
            "mod api; pub type Alias = { Token: . { mk; pub get; }; }; pub type { Default: .; Scoped: . { pub(api) mk; pub get; }; }",
        )
        .unwrap();
        let local = module_scope_from_surface(&module);
        let public = module_scope_from_surface_for_boundary(&module);
        for name in [
            "Token.mk",
            "Token.get",
            "Alias.mk",
            "Alias.get",
            "Default.mk",
            "Default.get",
            "Scoped.mk",
            "Scoped.get",
        ] {
            assert!(
                local.top_level.iter().any(|selected| selected == name),
                "{name}"
            );
        }
        for name in [
            "Token.get",
            "Alias.get",
            "Default.mk",
            "Default.get",
            "Scoped.get",
        ] {
            assert!(
                public.top_level.iter().any(|selected| selected == name),
                "{name}"
            );
        }
        for name in ["mk", "get", "Token.mk", "Alias.mk", "Scoped.mk"] {
            assert!(
                !public.top_level.iter().any(|selected| selected == name),
                "{name}"
            );
        }
    }

    #[test]
    fn boundary_imports_and_private_recursive_roles_are_not_reexports() {
        let module = crate::pass::parser::parse(
            "mod api; import other {fn imported; type Field} import elsewhere as alias; import __intrinsics__; rec { pub type { Visible: . | Hidden { mk; pub get; }; }; type { Hidden: . | Visible { pub mk; pub get; }; }; } pub type Row = Field & { Owned: .; };"
        ).unwrap();
        let scope = module_scope_from_surface_for_boundary(&module);
        for name in [
            "Visible",
            "Visible.get",
            "Row",
            "Owned",
            "Owned.mk",
            "Owned.get",
        ] {
            assert_eq!(
                resolve_in_module(name, &scope),
                RefOutcome::Resolved,
                "{name}"
            );
        }
        for name in [
            "imported",
            "field",
            "alias",
            "__left__",
            "Visible.mk",
            "Hidden",
            "Hidden.mk",
            "Hidden.get",
            "reused",
            "Reused",
        ] {
            assert!(
                !scope.top_level.iter().any(|selected| selected == name),
                "{name}"
            );
        }
        assert!(scope.imported.is_empty());
        assert!(scope.qualified_aliases.is_empty());
        assert!(!scope.intrinsics_in_scope);
    }

    #[test]
    fn resolve_in_module_imported() {
        let scope = ModuleScope {
            imported: vec!["SomeType".to_owned()],
            ..Default::default()
        };
        assert_eq!(resolve_in_module("SomeType", &scope), RefOutcome::Resolved);
    }

    #[test]
    fn resolve_in_module_unresolved() {
        let scope = ModuleScope::default();
        assert_eq!(resolve_in_module("unknown", &scope), RefOutcome::Unresolved);
    }

    #[test]
    fn resolve_qualified_path_accepted() {
        let scope = ModuleScope::default();
        // Qualified paths outside the documented package are accepted optimistically.
        assert_eq!(
            resolve_in_module("pkg.mod.foo", &scope),
            RefOutcome::Resolved
        );
    }

    #[test]
    fn resolve_in_package_exported_name() {
        let scope = PackageScope {
            exported_names: vec!["print".to_owned()],
            ..Default::default()
        };
        assert_eq!(resolve_in_package("print", &scope), RefOutcome::Resolved);
    }

    #[test]
    fn resolve_in_package_unresolved() {
        let scope = PackageScope::default();
        assert_eq!(
            resolve_in_package("unknown", &scope),
            RefOutcome::Unresolved
        );
    }

    #[test]
    fn check_refs_in_module_override_suppresses() {
        let scope = ModuleScope::default();
        let mut overrides = std::collections::HashSet::new();
        overrides.insert("foo".to_owned());
        // `foo` is not in scope, but it's overridden — no error.
        let errors = check_refs_in_module("[`foo`]", &scope, &overrides);
        assert!(errors.is_empty());
    }

    #[test]
    fn edit_distance_same() {
        assert_eq!(edit_distance("foo", "foo"), 0);
    }

    #[test]
    fn edit_distance_one_sub() {
        assert_eq!(edit_distance("foo", "bar"), 3);
        assert_eq!(edit_distance("foo", "fao"), 1);
    }

    #[test]
    fn closest_name_finds_near_match() {
        let candidates: Vec<String> = vec!["my_fn".to_owned(), "other".to_owned()];
        assert_eq!(closest_name("my_fn", &candidates), Some("my_fn"));
        assert_eq!(closest_name("my_fn_typo", &candidates), None); // too far
    }

    #[test]
    fn looks_like_qualified_path_valid() {
        assert!(looks_like_qualified_path("pkg.mod.foo"));
        assert!(looks_like_qualified_path("a.b"));
    }

    #[test]
    fn looks_like_qualified_path_invalid() {
        assert!(!looks_like_qualified_path(""));
        assert!(!looks_like_qualified_path("a..b"));
        assert!(!looks_like_qualified_path(".a"));
    }
}
