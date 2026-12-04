//! The single chokepoint for **documentable declarations**.
//!
//! Every consumer that walks a module looking for declarations to
//! document — `kio doc` (the Kiodoc site renderer), the REPL's `:doc`
//! command, and any future doc tooling — goes through
//! [`documented_items_module`] and consumes the resulting [`DocEntry`]
//! values rather than matching the AST [`Item`] enum directly.
//!
//! The point is **correct-by-construction ripple coverage**: the
//! `documented_items_module` builder below matches exhaustively with no
//! wildcard arm, so adding a new declaration kind to [`Item`] forces
//! the author to decide — right here — whether it is documentable, and
//! every downstream consumer picks the new kind up for free through the
//! shared enum. A new *consumer* likewise handles every kind by
//! construction (it matches [`DocEntry`], which is closed). This removes
//! the silent-drop failure mode where a new attachment point or a new
//! consumer quietly skips a kind.
//!
//! The field-presence-as-permission half of the design lives in the
//! AST: a documentable declaration struct carries a
//! `doc: Option<DocComment>` field; a non-documentable kind (today
//! only [`crate::ast::Equiv`]) simply lacks the field, so the parser's
//! doc-attachment helpers cannot attach a doc to it — attaching is a
//! compile error, not a silent drop.

use crate::ast::{
    DocComment, FnDef, HostFn, HostType, Item, Labels, LiteralAlias, Module, Newtype, Op, OpBody,
    OperatorGrammar, PackageFile, Surface, TypeAlias, TypeRecGroup, UserMacroDef, VariadicOperator,
};

/// One documentable declaration, borrowed from a Surface-phase
/// module. Recursive type entries retain their written group owner alongside
/// the selected declaration, and compact groups expose their nominal entries.
///
/// Consumers read a `DocEntry` through [`DocEntry::name`],
/// [`DocEntry::doc`], [`DocEntry::kind`], [`DocEntry::anchor`], and
/// [`DocEntry::signature`] — never by re-matching the AST. Not
/// `Copy`: operator spellings and generated nominal names are owned strings.
#[derive(Debug, Clone)]
pub enum DocEntry<'a> {
    Fn(&'a FnDef<Surface>),
    RecFn(&'a FnDef<Surface, ()>),
    TypeAlias(&'a TypeAlias<Surface>, Option<&'a TypeRecGroup>),
    LiteralAlias(&'a LiteralAlias<Surface>),
    Newtype(&'a Newtype<Surface>, Option<&'a TypeRecGroup>),
    /// The alias owner of a named compact `type T = { … };` declaration.
    Labels(&'a Labels<Surface>, &'a str, Option<&'a TypeRecGroup>),
    /// A nominal introduced by a compact group, rendered from its source owner.
    LabelNominal {
        labels: &'a Labels<Surface>,
        entry: &'a crate::ast::LabelEntry,
        name: String,
        group: Option<&'a TypeRecGroup>,
    },
    /// A fixed operator and its complete tagged grammar.
    Op(&'a Op<Surface>, String),
    /// A variadic operator and its complete tagged import projection.
    VariadicOperator(&'a VariadicOperator<Surface>, String),
    Macro(&'a UserMacroDef<Surface>),
    HostType(&'a HostType<Surface>),
    HostFn(&'a HostFn<Surface>),
}

impl<'a> DocEntry<'a> {
    /// The resolvable name of the documented declaration.
    pub fn name(&self) -> &str {
        match self {
            DocEntry::Fn(d) => &d.name,
            DocEntry::RecFn(d) => &d.name,
            DocEntry::TypeAlias(a, _) => &a.name,
            DocEntry::LiteralAlias(l) => &l.name,
            DocEntry::Newtype(n, _) => &n.name,
            DocEntry::Labels(_, name, _) => name,
            DocEntry::LabelNominal { name, .. } => name,
            DocEntry::Op(_, name) | DocEntry::VariadicOperator(_, name) => name,
            DocEntry::Macro(e) => &e.name,
            DocEntry::HostType(h) => &h.name,
            DocEntry::HostFn(h) => &h.name,
        }
    }

    /// The `///` doc-comment attached to the declaration, if any.
    /// Borrowed from the underlying AST node (lifetime `'a`), so the
    /// reference outlives this `DocEntry` value.
    pub fn doc(&self) -> Option<&'a DocComment> {
        match self {
            DocEntry::Fn(d) => d.doc.as_ref(),
            DocEntry::RecFn(d) => d.doc.as_ref(),
            DocEntry::TypeAlias(a, _) => a.doc.as_ref(),
            DocEntry::LiteralAlias(l) => l.doc.as_ref(),
            DocEntry::Newtype(n, _) => n.doc.as_ref(),
            DocEntry::Labels(t, _, _) | DocEntry::LabelNominal { labels: t, .. } => t.doc.as_ref(),
            DocEntry::Op(o, _) => o.doc.as_ref(),
            DocEntry::VariadicOperator(o, _) => o.doc.as_ref(),
            DocEntry::Macro(e) => e.doc.as_ref(),
            DocEntry::HostType(h) => h.doc.as_ref(),
            DocEntry::HostFn(h) => h.doc.as_ref(),
        }
    }

    /// The declaration-kind label used in rendered output
    /// (`"fn"`, `"type"`, `"host type"`, …).
    pub fn kind(&self) -> &'static str {
        match self {
            DocEntry::Fn(_) | DocEntry::RecFn(_) => "fn",
            DocEntry::TypeAlias(_, _)
            | DocEntry::Newtype(_, _)
            | DocEntry::LabelNominal { .. }
            | DocEntry::Labels(_, _, _) => "type",
            DocEntry::LiteralAlias(_) => "lit",
            DocEntry::Op(op, _) => match &op.body {
                crate::ast::OpBody::Normal {
                    kind: crate::ast::FixedOperatorKind::Macro,
                    ..
                } => "op_macro",
                crate::ast::OpBody::Normal { .. } => "op",
            },
            DocEntry::VariadicOperator(_, _) => "op_var",
            DocEntry::Macro(_) => "macro",
            DocEntry::HostType(_) => "host type",
            DocEntry::HostFn(_) => "host fn",
        }
    }

    /// Stable identity shared by the declaration's module and boundary sections.
    pub fn anchor(&self, module_path: &str) -> String {
        let (kind, identity) = match self {
            Self::Op(_, grammar) | Self::VariadicOperator(_, grammar) => ("op", grammar.clone()),
            other => ("item", other.name().to_owned()),
        };
        format!(
            "{kind}-{}-{}",
            encode_anchor_identity(module_path),
            encode_anchor_identity(&identity)
        )
    }

    /// The rendered signature line for this declaration.
    pub fn signature(&self) -> String {
        crate::pretty::pretty_item_signature(&self.as_item())
    }

    /// The canonical source for this declaration, excluding its doc comment.
    pub fn source(&self) -> String {
        crate::pretty::pretty_item_source(&self.as_item())
    }

    /// The bound-value type for this declaration, when it binds a value.
    pub fn ty(&self) -> Option<String> {
        crate::pretty::pretty_item_type(&self.as_item())
    }

    /// Exact written head of a type-oriented entry.
    pub fn type_name_span(&self) -> Option<crate::span::Span> {
        match self {
            Self::TypeAlias(alias, _) => Some(alias.name_span),
            Self::Newtype(newtype, _) => Some(newtype.name_span),
            Self::Labels(labels, _, _) => labels.type_alias_span,
            Self::LabelNominal { entry, .. } => Some(entry.name_span),
            _ => None,
        }
    }

    /// Selection visibility, independent of peers retained as source context.
    pub fn visibility(&self) -> &crate::ast::Visibility {
        match self {
            Self::Fn(function) => &function.vis,
            Self::RecFn(function) => &function.vis,
            Self::TypeAlias(alias, _) => &alias.vis,
            Self::LiteralAlias(literal) => &literal.vis,
            Self::Newtype(newtype, _) => &newtype.vis,
            Self::Labels(labels, _, _) | Self::LabelNominal { labels, .. } => &labels.vis,
            Self::Op(op, _) => &op.vis,
            Self::VariadicOperator(op, _) => &op.vis,
            Self::Macro(macro_def) => &macro_def.vis,
            Self::HostType(_) | Self::HostFn(_) => &crate::ast::Visibility::Public,
        }
    }

    pub fn is_exported(&self) -> bool {
        self.visibility().is_exported()
    }

    /// Re-wrap an entry as an owned [`Item`] for the existing
    /// pretty-printer entry point. Cheap clones of borrowed nodes.
    fn as_item(&self) -> Item<Surface> {
        let group = match self {
            Self::TypeAlias(_, group)
            | Self::Newtype(_, group)
            | Self::Labels(_, _, group)
            | Self::LabelNominal { group, .. } => *group,
            _ => None,
        };
        if let Some(group) = group {
            return Item::TypeRecGroup(group.clone());
        }
        match self {
            DocEntry::Fn(d) => Item::FnDef((*d).clone()),
            DocEntry::RecFn(d) => Item::FnDef((*d).clone().into_impure()),
            DocEntry::TypeAlias(a, _) => Item::TypeAlias((*a).clone()),
            DocEntry::LiteralAlias(l) => Item::LiteralAlias((*l).clone(), ()),
            DocEntry::Newtype(n, _) => Item::Newtype((*n).clone()),
            DocEntry::Labels(t, _, _) | DocEntry::LabelNominal { labels: t, .. } => {
                Item::Labels((*t).clone(), ())
            }
            DocEntry::Op(o, _) => Item::Op(Box::new((*o).clone()), ()),
            DocEntry::VariadicOperator(o, _) => Item::VariadicOperator(Box::new((*o).clone()), ()),
            DocEntry::Macro(e) => Item::Macro((*e).clone(), ()),
            DocEntry::HostType(h) => Item::HostType((*h).clone()),
            DocEntry::HostFn(h) => Item::HostFn((*h).clone()),
        }
    }
}

fn encode_anchor_identity(identity: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::new();
    for byte in identity.bytes() {
        if byte.is_ascii_alphanumeric() {
            encoded.push(char::from(byte));
        } else {
            encoded.push('_');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    encoded
}

/// Build every [`DocEntry`] represented by one module-body [`Item`].
/// Most items contribute zero or one entry; a recursion group contributes one
/// entry per member. The match is exhaustive so new declaration kinds cannot
/// silently disappear from documentation consumers.
pub fn documented_entries_for_item(item: &Item<Surface>) -> Vec<DocEntry<'_>> {
    match item {
        Item::FnDef(d) => vec![DocEntry::Fn(d)],
        Item::TypeAlias(a) => vec![DocEntry::TypeAlias(a, None)],
        Item::LiteralAlias(l, _) => vec![DocEntry::LiteralAlias(l)],
        Item::Newtype(n) => vec![DocEntry::Newtype(n, None)],
        Item::Labels(t, _) => labels_entries(t, None),
        Item::Op(o, _) => {
            let OpBody::Normal { kind, pattern, .. } = &o.body;
            vec![DocEntry::Op(
                o,
                OperatorGrammar::fixed(*kind, pattern).render(),
            )]
        }
        Item::VariadicOperator(o, _) => vec![DocEntry::VariadicOperator(
            o,
            OperatorGrammar::variadic(&o.open, &o.spec).render(),
        )],
        Item::Macro(e, _) => vec![DocEntry::Macro(e)],
        Item::HostType(h) => vec![DocEntry::HostType(h)],
        Item::HostFn(h) => vec![DocEntry::HostFn(h)],
        Item::RecGroup(g, _) => g.members.iter().map(DocEntry::RecFn).collect(),
        Item::TypeRecGroup(g) => g
            .members
            .iter()
            .flat_map(|member| match member {
                crate::ast::TypeRecMember::TypeAlias(alias) => {
                    vec![DocEntry::TypeAlias(alias, Some(g))]
                }
                crate::ast::TypeRecMember::Newtype(newtype) => {
                    vec![DocEntry::Newtype(newtype, Some(g))]
                }
                crate::ast::TypeRecMember::Labels(labels, _) => labels_entries(labels, Some(g)),
            })
            .collect(),
        Item::Equiv(_, _) => Vec::new(),
    }
}

fn labels_entries<'a>(labels: &'a Labels, group: Option<&'a TypeRecGroup>) -> Vec<DocEntry<'a>> {
    let mut entries = Vec::new();
    if let Some(name) = labels.type_alias_name.as_deref() {
        entries.push(DocEntry::Labels(labels, name, group));
    }
    entries.extend(labels.entries.iter().filter_map(|entry| {
        let name = entry.name.clone();
        (labels.type_alias_name.as_ref() != Some(&name)).then_some(DocEntry::LabelNominal {
            labels,
            entry,
            name,
            group,
        })
    }));
    entries
}

/// Kiodoc owners in source order, including unnamed recursive type groups.
#[cfg(feature = "cli")]
pub(crate) fn attached_comments<'a>(module: &'a Module) -> Vec<(&'a str, &'a DocComment)> {
    let mut comments = Vec::new();
    let mut add = |name: &'a str, doc: Option<&'a DocComment>| {
        if let Some(doc) = doc {
            comments.push((name, doc));
        }
    };
    add("", module.doc.as_ref());
    for item in &module.items {
        match item {
            Item::RecGroup(group, _) => {
                for member in &group.members {
                    add(&member.name, member.doc.as_ref());
                }
            }
            Item::TypeRecGroup(group) => {
                add("", group.doc.as_ref());
                for member in &group.members {
                    match member {
                        crate::ast::TypeRecMember::TypeAlias(d) => add(&d.name, d.doc.as_ref()),
                        crate::ast::TypeRecMember::Newtype(d) => add(&d.name, d.doc.as_ref()),
                        crate::ast::TypeRecMember::Labels(d, _) => {
                            add(d.type_alias_name.as_deref().unwrap_or(""), d.doc.as_ref())
                        }
                    }
                }
            }
            _ => {
                let (name, doc) = item_name_and_doc(item);
                add(name, doc);
            }
        }
    }
    comments
}

/// The name and doc-comment of an [`Item`], if it has one.
#[cfg(feature = "cli")]
fn item_name_and_doc(item: &Item) -> (&str, Option<&DocComment>) {
    let (name, doc) = match item {
        Item::FnDef(f) => (f.name.as_str(), f.doc.as_ref()),
        Item::TypeAlias(a) => (a.name.as_str(), a.doc.as_ref()),
        Item::Newtype(n) => (n.name.as_str(), n.doc.as_ref()),
        Item::LiteralAlias(l, _) => (l.name.as_str(), l.doc.as_ref()),
        Item::Labels(t, _) => (t.type_alias_name.as_deref().unwrap_or(""), t.doc.as_ref()),
        Item::Op(o, _) => ("", o.doc.as_ref()),
        Item::VariadicOperator(f, _) => ("", f.doc.as_ref()),
        Item::Macro(s, _) => (s.name.as_str(), s.doc.as_ref()),
        Item::HostType(h) => (h.name.as_str(), h.doc.as_ref()),
        Item::HostFn(h) => (h.name.as_str(), h.doc.as_ref()),
        Item::RecGroup(_, _) => ("", None),
        Item::TypeRecGroup(_) => ("", None),
        Item::Equiv(_, _) => ("", None),
    };
    (name, doc)
}

/// Resolve one exact documentable declaration represented by `item`.
pub fn doc_entry_for_name<'a>(item: &'a Item<Surface>, name: &str) -> Option<DocEntry<'a>> {
    documented_entries_for_item(item)
        .into_iter()
        .find(|entry| entry.name() == name)
}

/// Build the [`DocEntry`] list for a module body, in source order.
///
/// The match is **exhaustive with no wildcard**: a new [`Item`]
/// variant forces a deliberate documentable / non-documentable
/// decision here. `equiv` is the sole non-documentable module item
/// (a test-claim with no public-API surface). Anonymous nominal groups expose
/// their entries without introducing an aggregate declaration name.
pub fn documented_items_module(module: &Module<Surface>) -> Vec<DocEntry<'_>> {
    module
        .items
        .iter()
        .flat_map(documented_entries_for_item)
        .collect()
}

/// Exact public declarations, retaining their original source owners and order.
pub fn exported_documented_items_module(module: &Module<Surface>) -> Vec<DocEntry<'_>> {
    documented_items_module(module)
        .into_iter()
        .filter(DocEntry::is_exported)
        .collect()
}

/// The package file carries no documentable declarations — its only
/// content is the `bridge { … }` glob list, which selects modules
/// rather than naming declarations. The host contract surface is
/// derived by scanning the bridged modules, whose `host` and `pub`
/// items are documented through [`documented_items_module`].
pub fn documented_items_package_file(_package_file: &PackageFile<Surface>) -> Vec<DocEntry<'_>> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundary_projection_selects_each_declaration_kind_by_exact_visibility() {
        let declarations = [
            "fn value(x: .) -> . { x }",
            "type Alias = .;",
            "lit text = \"x\";",
            "type { Box: . { mk; get; }; }",
            "type Row = { Field: .; };",
            "type { Field: .; }",
            "type Forward = Field;",
            "op _ + _ { impl add; };",
            "op_var [* *] { foldl push empty; };",
            "macro choose : . -> . { impl choose_impl; };",
        ];
        for declaration in declarations {
            for visibility in ["", "pub(api) ", "pub "] {
                let module =
                    crate::pass::parser::parse(&format!("mod api; {visibility}{declaration}"))
                        .unwrap();
                let local = documented_items_module(&module);
                assert!(!local.is_empty(), "{declaration}");
                if declaration.starts_with("op_var ") {
                    assert_eq!(local[0].kind(), "op_var");
                    assert_eq!(local[0].name(), "op_var [* *]");
                }
                let public = exported_documented_items_module(&module);
                assert_eq!(
                    public.len(),
                    if visibility == "pub " { local.len() } else { 0 },
                    "{visibility}{declaration}"
                );
            }
        }
        let hosts = crate::pass::parser::parse(
            "mod api; host type Text role(str); host fn emit(value: Text) -> .;",
        )
        .unwrap();
        assert_eq!(exported_documented_items_module(&hosts).len(), 2);
    }

    #[test]
    fn anchors_encode_complete_module_and_operator_identities() {
        let identities = ["a/b", "a.b", "a_b", "a-b", "a_2fb", "a b", "é", "_c3_a9"];
        let encoded = identities.map(encode_anchor_identity);
        assert_eq!(
            encoded
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            identities.len()
        );
        assert_eq!(encode_anchor_identity("pkg/left"), "pkg_2fleft");
        assert_eq!(encode_anchor_identity("é"), "_c3_a9");
        let module = crate::pass::parser::parse(
            "mod pkg/math; op - __ { impl negate; }; op _ - __ { impl subtract; };",
        )
        .unwrap();
        let entries = documented_items_module(&module);
        assert_eq!(
            entries.iter().map(DocEntry::name).collect::<Vec<_>>(),
            ["op - __", "op _ - __"]
        );
        let anchors = entries
            .iter()
            .map(|entry| entry.anchor("pkg/math"))
            .collect::<Vec<_>>();
        assert_eq!(
            anchors,
            [
                "op-pkg_2fmath-op_20_2d_20_5f_5f",
                "op-pkg_2fmath-op_20_5f_20_2d_20_5f_5f"
            ]
        );
        assert_ne!(entries[0].anchor("pkg/math"), entries[0].anchor("pkg.math"));
    }

    #[test]
    fn compact_nominals_keep_the_written_owner_and_ordinary_rhs() {
        let module = crate::pass::parser::parse(
            "mod pkg; type { Field: .; } type Row = Field & { Other: .; };",
        )
        .unwrap();
        let entries = documented_items_module(&module);
        let names = entries.iter().map(DocEntry::name).collect::<Vec<_>>();
        assert_eq!(names, ["Field", "Row", "Other"]);
        for (name, owner) in [
            ("Field", "type { Field: . }"),
            ("Other", "type Row = Field & { Other: . };"),
        ] {
            let entry = entries.iter().find(|entry| entry.name() == name).unwrap();
            assert_eq!(entry.kind(), "type");
            assert_eq!(entry.signature(), owner);
            assert_eq!(entry.source(), owner);
            assert_eq!(entry.ty(), None);
        }
    }

    #[test]
    fn alias_docs_keep_their_written_identity() {
        let module = crate::pass::parser::parse(concat!(
            "mod pkg; fn field() -> . { () }\n",
            "/// The alias.\n",
            "pub type Field = Original;\n",
        ))
        .unwrap();
        let entries = documented_items_module(&module);
        assert_eq!(
            entries.iter().map(DocEntry::name).collect::<Vec<_>>(),
            ["field", "Field"]
        );
        let forward = &entries[1];
        assert_eq!(forward.kind(), "type");
        assert_eq!(forward.signature(), "pub type Field = Original;");
        assert_eq!(forward.source(), "pub type Field = Original;");
        assert!(forward.doc().is_some());
        assert!(forward.is_exported());
        assert!(forward.type_name_span().is_some());
        assert_eq!(forward.ty(), None);
        assert_eq!(forward.anchor("pkg"), "item-pkg-Field");
        assert_ne!(forward.anchor("pkg"), entries[0].anchor("pkg"));
        assert!(doc_entry_for_name(&module.items[1], "field").is_none());
        assert!(doc_entry_for_name(&module.items[1], "Field").is_some());
        assert!(doc_entry_for_name(&module.items[1], "{field}").is_none());
    }

    #[test]
    fn rec_group_documents_every_module_member() {
        let module = crate::pass::parser::parse(
            "mod pkg/main; rec(loop) { fn local(value: .) -> . { recur exported(value) }; pub fn exported(value: .) -> . { recur local(value) } }",
        )
        .expect("fixture parses");
        let names = documented_items_module(&module)
            .into_iter()
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(names, ["local", "exported"]);
    }
}
