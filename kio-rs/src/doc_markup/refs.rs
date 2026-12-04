//! Inline intra-doc reference scanner and resolver.
//!
//! Kiodoc supports `` [`name`] `` intra-doc links inside the prose of
//! both `.md` files and `///` doc-comments. When `kio doc check` encounters
//! such a link, it validates that `name` is in scope — against the
//! surrounding module's name resolution rules for `///` doc-comments, and
//! against the package's exported names for `.md` files.
//!
//! See [`specs/kiodoc.md`](../../../../specs/kiodoc.md) §
//! "Intra-doc references" for the full contract.
//!
//! ## Syntax
//!
//! The canonical spelling is `` [`name`] `` — backticks inside the
//! brackets. The backticks are part of the Kiodoc syntax: plain
//! `[name]` without backticks is treated as regular Markdown link text
//! and is not validated.
//!
//! ## Override semantics
//!
//! A standard Markdown reference-link definition (`[name]: url`) in prose
//! overrides auto-resolution for that key. Definitions inside fenced
//! examples are literal example text and do not participate.
//!
//! ## Name forms
//!
//! Two forms are accepted, mirroring imports:
//!
//! - **Simple name** — a single identifier (declaration name, imported
//!   alias). Operators are spelled as their token sequence.
//! - **Qualified path** — a module-qualified item (`pkg/mod.name`),
//!   the module segments `/`-separated and the item reached with `.`,
//!   or an alias-rooted member access (`m.name`).
//!
//! ## Resolution scope
//!
//! - Inside a `///` doc-comment: the module's top-level scope (all
//!   declared items, all items brought in by `import`, including private
//!   ones) and the declared item's own name.
//! - Inside a `.md` file: the package's exported names plus any
//!   qualified path the package's module structure can reach.

/// One intra-doc reference found in a prose text block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntraRef {
    /// The `name` payload inside `` [`name`] ``.
    pub name: String,
    /// Byte offset of the `` [`name`] `` pattern inside the prose
    /// text it was found in (not the overall source file).
    pub offset: u32,
}

/// Scope context for resolving intra-doc references inside a `///`
/// doc-comment on a module-level item.
///
/// The resolver checks this against `[`name`]` occurrences found by
/// [`scan_refs`]. Resolution succeeds when `name` appears in any of
/// the sets here.
#[derive(Debug, Default)]
pub struct ModuleScope {
    /// Top-level item names declared in the module (all items, whether
    /// `pub` or not — doc-comments see private items, same as `{@}`
    /// snippets).
    pub top_level: Vec<String>,
    /// Names brought in by `import` statements in the module's import
    /// block. This includes selectively-imported names and the alias
    /// introduced by `import … as alias;`.
    pub imported: Vec<String>,
    /// Qualified-import aliases from `import path/to/mod as m;`. Listed
    /// separately so the docref resolver can accept `m.name` paths.
    pub qualified_aliases: Vec<String>,
    /// Whether `import __intrinsics__;` is in scope — lets `` [`__left__`] ``
    /// etc. resolve.
    pub intrinsics_in_scope: bool,
    /// Type declaration names. The `` [`@type term`] `` directive rejects
    /// these selectors; constructor and projector value paths are separate.
    pub type_level: Vec<(String, TypeLevelKind)>,
}

/// The declaration kind behind a selector that has no bound-value type.
/// Used to phrase the kind-aware `@type` rejection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeLevelKind {
    /// A `type Name = …;` declaration.
    TypeAlias,
    /// A named compact `type Name = { … };` alias.
    Labels,
    /// A nominal `type { Name: …; }` declaration.
    Newtype,
    /// A `host type Name;` declaration.
    HostType,
}

#[cfg(feature = "surface")]
impl TypeLevelKind {
    /// A human-readable description of the kind, for diagnostics —
    /// e.g. "a type alias", "a nominal type".
    pub fn describe(self) -> &'static str {
        match self {
            TypeLevelKind::TypeAlias => "a type alias",
            TypeLevelKind::Labels => "a type alias",
            TypeLevelKind::Newtype => "a nominal type",
            TypeLevelKind::HostType => "a `host type`",
        }
    }
}

/// A resolved or overridden reference — the outcome of
/// [`check_refs`] for one `` [`name`] `` form.
#[cfg(feature = "surface")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefOutcome {
    /// The name was found in the active scope.
    Resolved,
    /// A Markdown reference-link definition overrode the auto-resolution
    /// for this key — no further checking is performed.
    Overridden,
    /// The name was not found in any scope.
    Unresolved,
}

// ---- Scanner ----------------------------------------------------------------

/// Scan `text` for `` [`name`] `` intra-doc reference patterns and
/// return the list of references found. Text blocks should be
/// prose (not fence bodies — fence bodies are validated separately
/// via the harness/snippet machinery).
///
/// A pattern is `` [`name`] `` where `name` matches
/// `[^`\]]+` (anything except backtick and `]`). Leading and
/// trailing whitespace inside the backticks is significant — names
/// may be operators with spaces like `_ + _`.
///
/// An override definition (`[name]: ...`) found in the same text
/// is collected into `overrides`; callers pass that to
/// [`check_refs`] to suppress auto-resolution for those keys.
pub fn scan_refs(text: &str) -> Vec<IntraRef> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;

    while i < len {
        if let Some(end) = crate::doc_markup::lexical::inline_literal_end(text, i) {
            i = end;
            continue;
        }
        // Look for `[`
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        // We found `[`. Now check if it's followed by a backtick.
        let bracket_start = i;
        i += 1;
        if i >= len || bytes[i] != b'`' {
            // Not `[`…` — skip; may be plain `[text]` or `[text](url)`.
            continue;
        }
        i += 1; // consume the backtick
        // Scan to the closing backtick.
        let name_start = i;
        while i < len && bytes[i] != b'`' && bytes[i] != b']' && bytes[i] != b'\n' {
            i += 1;
        }
        if i >= len || bytes[i] != b'`' {
            // Didn't find a closing backtick (hit ] or newline first) — not a ref.
            continue;
        }
        let name_end = i;
        i += 1; // consume the closing backtick
        // Require a `]` immediately after the closing backtick.
        if i >= len || bytes[i] != b']' {
            continue;
        }
        i += 1; // consume the `]`

        let name = &text[name_start..name_end];
        if name.is_empty() {
            continue;
        }
        // Skip if the name starts with `@` — those are directive patterns
        // (`` [`@KEYWORD(ARG)`] ``) handled by the directive scanner, not
        // plain intra-doc refs.
        if name.starts_with('@') {
            continue;
        }
        // Skip if the next non-whitespace token after `]` is `(`, `[`, or `:` —
        // those are standard Markdown inline link, reference link *use*,
        // and reference-link *definition* patterns. We only want the
        // bare `` [`name`] `` form.
        let peek = text[i..].trim_start();
        if peek.starts_with('(') || peek.starts_with('[') {
            continue;
        }

        out.push(IntraRef {
            name: name.to_owned(),
            offset: bracket_start as u32,
        });
    }

    out
}

/// Collect all reference-link definition keys from `text`. A reference-
/// link definition is a line of the form `[key]: ...` where `key`
/// does not start with a backtick (those are the intra-doc refs). This
/// lets authors override auto-resolution by adding `[name]: url` to
/// their document.
///
/// Returns the set of override keys found.
pub fn collect_ref_overrides(text: &str) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let prose = super::parse::blank_fences(text);
    for line in prose.lines() {
        if let Some(key) = crate::doc_markup::lexical::reference_definition_key(line) {
            set.insert(key.text.to_owned());
        }
    }
    set
}

// ---- Resolution against a module scope -------------------------------------

/// The binding selected by a module doc link or directive. Qualified source
/// paths without a local binding are admitted optimistically by Kiodoc.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(crate) enum ModuleRefTarget {
    Declaration,
    Import,
    AliasRoot,
    Intrinsic,
    External,
}

/// Check whether `name` is in scope in a Kio module, given the
/// pre-collected [`ModuleScope`]. Returns the resolution outcome.
///
/// This is the resolution rule for `[`name`]` inside a `///`
/// doc-comment: names brought in by `import`, top-level declarations,
/// qualified-import aliases, and (when `import __intrinsics__` is
/// present) the intrinsic names.
#[cfg(feature = "surface")]
pub fn resolve_in_module(name: &str, scope: &ModuleScope) -> RefOutcome {
    if module_ref_target(name, scope).is_some() {
        RefOutcome::Resolved
    } else {
        RefOutcome::Unresolved
    }
}

pub(crate) fn module_ref_target(name: &str, scope: &ModuleScope) -> Option<ModuleRefTarget> {
    if scope.top_level.iter().any(|n| n == name) {
        return Some(ModuleRefTarget::Declaration);
    }
    if scope.imported.iter().any(|n| n == name) {
        return Some(ModuleRefTarget::Import);
    }

    // Qualified path: `prefix<sep>rest`. An alias-rooted member
    // access (`m.name`) has a single-segment alias prefix; a
    // module-qualified item (`pkg/mod.name`) leads with a module
    // segment. The leading segment ends at the first `/` or `.`.
    if let Some(sep) = name.find(['/', '.']) {
        let prefix = &name[..sep];
        if scope.qualified_aliases.iter().any(|a| a == prefix) {
            return Some(ModuleRefTarget::AliasRoot);
        }
        // Not a known alias prefix → fall through to plain name check.
        // A fully-qualified path with a package prefix (e.g. `pkg/mod.name`)
        // can't be validated without the package graph; accept it optimistically
        // if it looks like a valid qualified path (no spaces, valid ident segments).
        if looks_like_qualified_path(name) {
            return Some(ModuleRefTarget::External);
        }
        return None;
    }

    if scope.intrinsics_in_scope && is_intrinsic(name) {
        return Some(ModuleRefTarget::Intrinsic);
    }

    None
}

// ---- Scope builders ---------------------------------------------------------

/// Query aliases select a declaration without replacing its canonical identity.
pub(crate) fn documented_entry_matches_reference(
    entry: &crate::doc_entry::DocEntry<'_>,
    name: &str,
) -> bool {
    entry.name() == name
        || matches!(entry, crate::doc_entry::DocEntry::Op(op, _)
            if operator_token_name(op).as_deref() == Some(name))
}

pub(crate) fn operator_token_name(op: &crate::ast::Op) -> Option<String> {
    let crate::ast::OpBody::Normal { pattern, .. } = &op.body;
    operator_pattern_token_name(pattern)
}

pub(crate) fn operator_pattern_token_name(pattern: &[crate::ast::OpPart]) -> Option<String> {
    let tokens = pattern
        .iter()
        .filter_map(|part| match part {
            crate::ast::OpPart::Token { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    (!tokens.is_empty()).then_some(tokens)
}

/// Build a [`ModuleScope`] from a parsed Kio `Surface` module. This is
/// the lightweight scope extraction used by the Kiodoc ref checker — it
/// does not require a full desugar or type-check pass.
pub fn module_scope_from_surface(module: &crate::ast::Module<crate::ast::Surface>) -> ModuleScope {
    module_scope_from_surface_impl(module)
}

fn add_label_nominals(scope: &mut ModuleScope, labels: &crate::ast::Labels) {
    for entry in labels.entries.iter() {
        let name = entry.name.clone();
        if labels.type_alias_name.as_ref() != Some(&name) {
            scope.top_level.push(name.clone());
            scope.type_level.push((name, TypeLevelKind::Newtype));
        }
        add_compact_member_names(scope, entry, &entry.name, false);
    }
    if let Some(entry) = crate::ast::named_labels_identity_alias_entry(labels) {
        add_compact_member_names(
            scope,
            entry,
            labels.type_alias_name.as_ref().unwrap(),
            false,
        );
    }
}

pub(crate) fn add_compact_member_names(
    scope: &mut ModuleScope,
    entry: &crate::ast::LabelEntry,
    owner_name: &str,
    exported_only: bool,
) {
    if let Some(members) = &entry.members {
        for member in [&members.constructor, &members.projector] {
            if !exported_only || member.vis.is_exported() {
                scope
                    .top_level
                    .push(format!("{owner_name}.{}", member.name));
            }
        }
    } else {
        scope
            .top_level
            .extend([format!("{owner_name}.mk"), format!("{owner_name}.get")]);
    }
}

fn module_scope_from_surface_impl(module: &crate::ast::Module<crate::ast::Surface>) -> ModuleScope {
    let mut scope = ModuleScope {
        intrinsics_in_scope: false,
        ..Default::default()
    };

    // Collect names from import statements.
    for u in &module.imports {
        match &u.kind {
            crate::ast::ImportKind::Intrinsics => {
                scope.intrinsics_in_scope = true;
            }
            crate::ast::ImportKind::Selective { items, .. } => {
                for item in items {
                    if let Some(name) = item.as_local_name() {
                        scope.imported.push(name.to_owned());
                    } else if let crate::ast::ImportItem::OperatorPattern {
                        grammar, alias, ..
                    } = item
                    {
                        let grammar = alias.as_ref().map_or(grammar, |alias| &alias.local);
                        scope.imported.push(grammar.render());
                        if let crate::ast::OperatorGrammar::Fixed { pattern, .. } = grammar
                            && let Some(name) = operator_pattern_token_name(pattern)
                        {
                            scope.imported.push(name);
                        }
                    }
                }
            }
            crate::ast::ImportKind::Qualified { alias, .. } => {
                scope.imported.push(alias.clone());
                scope.qualified_aliases.push(alias.clone());
            }
            crate::ast::ImportKind::Comptime => {
                scope.imported.extend(
                    crate::comptime::PUBLIC_COMPTIME_NAMES
                        .iter()
                        .map(|name| (*name).to_owned()),
                );
            }
        }
    }

    // Collect top-level item names.
    for item in &module.items {
        if let crate::ast::Item::RecGroup(group, _ext) = item {
            scope
                .top_level
                .extend(group.members.iter().map(|member| member.name.clone()));
        } else if let crate::ast::Item::TypeRecGroup(group) = item {
            scope
                .top_level
                .extend(group.members.iter().filter_map(|member| match member {
                    crate::ast::TypeRecMember::TypeAlias(alias) => Some(alias.name.clone()),
                    crate::ast::TypeRecMember::Newtype(newtype) => Some(newtype.name.clone()),
                    crate::ast::TypeRecMember::Labels(labels, _) => labels.type_alias_name.clone(),
                }));
        } else {
            let name = surface_item_name(item);
            if !name.is_empty() {
                scope.top_level.push(name.to_owned());
            }
        }
        // Record aliases and nominal types so the `@type` directive can
        // reject non-value selectors. The
        // `op` item's resolvable name is the bound function, a
        // value-level name, so `op` is not type-level.
        match item {
            crate::ast::Item::TypeAlias(a) => scope
                .type_level
                .push((a.name.clone(), TypeLevelKind::TypeAlias)),
            crate::ast::Item::Newtype(nt) => scope
                .type_level
                .push((nt.name.clone(), TypeLevelKind::Newtype)),
            crate::ast::Item::Labels(labels, _ext) => {
                if let Some(alias_name) = &labels.type_alias_name {
                    scope
                        .type_level
                        .push((alias_name.clone(), TypeLevelKind::Labels));
                }
                add_label_nominals(&mut scope, labels);
            }
            crate::ast::Item::HostType(h) => scope
                .type_level
                .push((h.name.clone(), TypeLevelKind::HostType)),
            crate::ast::Item::TypeRecGroup(group) => {
                for member in &group.members {
                    match member {
                        crate::ast::TypeRecMember::TypeAlias(alias) => scope
                            .type_level
                            .push((alias.name.clone(), TypeLevelKind::TypeAlias)),
                        crate::ast::TypeRecMember::Newtype(newtype) => scope
                            .type_level
                            .push((newtype.name.clone(), TypeLevelKind::Newtype)),
                        crate::ast::TypeRecMember::Labels(labels, _) => {
                            if let Some(name) = &labels.type_alias_name {
                                scope.type_level.push((name.clone(), TypeLevelKind::Labels));
                            }
                            add_label_nominals(&mut scope, labels);
                        }
                    }
                }
            }
            _ => {}
        }
        // Nominal constructors and projectors retain their qualified owner.
        if let crate::ast::Item::Newtype(nt) = item {
            scope
                .top_level
                .push(format!("{}.{}", nt.name, nt.constructor.name));
            scope
                .top_level
                .push(format!("{}.{}", nt.name, nt.projector.name));
        }
        if let crate::ast::Item::TypeRecGroup(group) = item {
            for member in &group.members {
                match member {
                    crate::ast::TypeRecMember::Newtype(newtype) => {
                        scope
                            .top_level
                            .push(format!("{}.{}", newtype.name, newtype.constructor.name));
                        scope
                            .top_level
                            .push(format!("{}.{}", newtype.name, newtype.projector.name));
                    }
                    crate::ast::TypeRecMember::TypeAlias(_)
                    | crate::ast::TypeRecMember::Labels(_, _) => {}
                }
            }
        }
        if matches!(
            item,
            crate::ast::Item::Op(..) | crate::ast::Item::VariadicOperator(..)
        ) {
            for entry in crate::doc_entry::documented_entries_for_item(item) {
                scope.top_level.push(entry.name().to_owned());
            }
            if let crate::ast::Item::Op(op, _) = item
                && let Some(name) = operator_token_name(op)
            {
                scope.top_level.push(name);
            }
        }
    }

    scope
}

/// Extract the declared name for a `Surface` item. Returns `""` for
/// anonymous items (unnamed compact groups, `equiv`, `op`).
fn surface_item_name(item: &crate::ast::Item<crate::ast::Surface>) -> &str {
    match item {
        crate::ast::Item::FnDef(d) => &d.name,
        crate::ast::Item::TypeAlias(a) => &a.name,
        crate::ast::Item::LiteralAlias(l, _ext) => &l.name,
        crate::ast::Item::Newtype(d) => &d.name,
        crate::ast::Item::Macro(s, _ext) => &s.name,
        crate::ast::Item::Labels(t, _ext) => t.type_alias_name.as_deref().unwrap_or(""),
        crate::ast::Item::Equiv(e, _ext) => &e.name,
        crate::ast::Item::RecGroup(g, _ext) => g
            .members
            .first()
            .map(|member| member.name.as_str())
            .unwrap_or(""),
        crate::ast::Item::TypeRecGroup(_) => "",
        crate::ast::Item::Op(o, _ext) => {
            // Op's function path is the resolvable name — the last
            // segment is the local function name.
            match &o.body {
                crate::ast::OpBody::Normal { function, .. } => {
                    function.last().map(|s| s.as_str()).unwrap_or("")
                }
            }
        }
        crate::ast::Item::VariadicOperator(_, _ext) => "",
        crate::ast::Item::HostType(h) => &h.name,
        crate::ast::Item::HostFn(h) => &h.name,
    }
}

// ---- Diagnostics helpers ----------------------------------------------------

// ---- Helpers ----------------------------------------------------------------

/// True if `name` looks like a valid qualified path — a module path
/// whose segments are `/`-separated, reaching an item with `.`
/// (`pkg/util.name`), or an alias-rooted member access (`m.name`).
/// Each segment between separators must be a non-empty string of
/// ASCII letters, digits, or underscores. This is a loose syntactic
/// check — we don't validate paths outside the documented package.
pub(crate) fn looks_like_qualified_path(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    name.split(['/', '.'])
        .all(|seg| !seg.is_empty() && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// The intrinsic names brought into scope by `import __intrinsics__;`.
const INTRINSICS: &[&str] = &[
    "__left__",
    "__right__",
    "__either__",
    "__pair__",
    "__fst__",
    "__snd__",
    "__if_then_else__",
    "__and__",
    "__or__",
    "__absurd__",
];

fn is_intrinsic(name: &str) -> bool {
    INTRINSICS.contains(&name)
}
