//! Reachability through source declarations in the selected package.
use super::{
    DeclarationGraph, ModuleWarning, SourceWarning, SourceWarningKind, private_declaration,
};
use crate::ast::{Item, Module, ModulePath, TypeMember, Visibility};
use crate::doc_entry::{DocEntry, documented_entries_for_item};
#[cfg(feature = "lsp")]
use crate::error::Fix;
use crate::error::FixEdit;
use crate::pass::lexer::Token;
use crate::pass::resolve::{IdentityAliasNewtypeIndex, intersect_visibility, is_visible};
use crate::span::Span;
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(serde::Serialize, serde::Deserialize)]
struct Declaration<R> {
    name: String,
    head: Span,
    visibility: Visibility,
    kind: Cow<'static, str>,
    removal: R,
    diagnose_private: bool,
}

struct DeclarationRange {
    span: Span,
    index: usize,
    prefix_end: u32,
}

struct DeclarationOwners(Vec<DeclarationRange>);

impl DeclarationOwners {
    fn new(spans: impl IntoIterator<Item = Span>) -> Self {
        let mut ranges: Vec<_> = spans
            .into_iter()
            .enumerate()
            .map(|(index, span)| DeclarationRange {
                span,
                index,
                prefix_end: span.end,
            })
            .collect();
        ranges.sort_unstable_by_key(|range| range.span.start);
        let mut end = 0;
        for range in &mut ranges {
            end = end.max(range.span.end);
            range.prefix_end = end;
        }
        Self(ranges)
    }

    fn candidates(&self, span: Span) -> &[DeclarationRange] {
        let start_before_reference = self
            .0
            .partition_point(|range| range.span.start <= span.start);
        let ranges = &self.0[..start_before_reference];
        // An earlier declaration can enclose several later declaration spans.
        let end_before_reference = ranges.partition_point(|range| range.prefix_end < span.end);
        &ranges[end_before_reference..]
    }

    fn owner(&self, span: Span) -> Option<usize> {
        self.candidates(span)
            .iter()
            .filter(|range| span.end <= range.span.end)
            .min_by_key(|range| (range.span.end - range.span.start, range.index))
            .map(|range| range.index)
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ModuleWarningGraph<R> {
    module: String,
    module_path: ModulePath,
    member_edges: Vec<(usize, String, String, String)>,
    declarations: Vec<Declaration<R>>,
    edges: Vec<(usize, String, String)>,
    uncertain_docs: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ModuleWarningFacts {
    graph: ModuleWarningGraph<bool>,
    warnings: Vec<ModuleWarning>,
}

impl ModuleWarningFacts {
    pub(crate) fn matches_source(&self, name: &str, path: &ModulePath, source: &str) -> bool {
        let span_in_source = |span: Span| {
            span.start <= span.end
                && source.is_char_boundary(span.start as usize)
                && source.is_char_boundary(span.end as usize)
        };
        let graph = &self.graph;
        let declarations = graph.declarations.len();
        graph.module == name
            && graph.module_path == *path
            && graph
                .edges
                .iter()
                .all(|(owner, _, _)| *owner < declarations)
            && graph
                .member_edges
                .iter()
                .all(|(owner, _, _, _)| *owner < declarations)
            && graph
                .declarations
                .iter()
                .all(|decl| span_in_source(decl.head))
            && self
                .warnings
                .iter()
                .all(|warning| span_in_source(warning.span))
    }
}

pub(crate) struct ModuleWarnings {
    path: PathBuf,
    graph: ModuleWarningGraph<Vec<FixEdit>>,
    drivers: Vec<(Span, std::ops::Range<usize>)>,
    owners: DeclarationOwners,
    pub(super) warnings: Vec<SourceWarning>,
}

impl ModuleWarnings {
    pub(super) fn new(
        file: &Path,
        module: &Module,
        tokens: &[Token],
        source: &str,
        uncertain_docs: bool,
    ) -> Self {
        let mut declarations = Vec::new();
        let mut declaration_spans = Vec::new();
        let mut edges = Vec::new();
        let mut drivers = Vec::new();
        let module_name = module.path.segments.join("/");
        for item in &module.items {
            let item_start = declarations.len();
            let private = private_declaration(source, tokens, item);
            if let Item::Equiv(e, _) = item {
                declaration_spans.push(e.meta.span);
                declarations.push(Declaration {
                    name: format!("equiv {}", e.name),
                    head: e.name_span,
                    visibility: Visibility::Public,
                    kind: Cow::Borrowed("equiv"),
                    removal: Vec::new(),
                    diagnose_private: false,
                });
            }
            for entry in documented_entries_for_item(item) {
                let name = entry.name();
                let kind = match entry {
                    DocEntry::Fn(_) | DocEntry::RecFn(_) => "function",
                    DocEntry::Op(_, _) | DocEntry::VariadicOperator(_, _) => "operator",
                    _ => entry.kind(),
                };
                let span = match &entry {
                    DocEntry::Fn(d) => d.meta.span,
                    DocEntry::RecFn(d) => d.meta.span,
                    DocEntry::TypeAlias(d, _) => d.meta.span,
                    DocEntry::Newtype(d, _) => d.meta.span,
                    DocEntry::Labels(d, _, _) => d.meta.span,
                    DocEntry::LabelNominal { entry, .. } => entry.meta.span,
                    _ => item.span(),
                };
                let head = entry
                    .type_name_span()
                    .or_else(|| match &entry {
                        DocEntry::Macro(d) => Some(d.name_span),
                        DocEntry::VariadicOperator(_, _) => {
                            crate::tokens::find_ident_in_span(tokens, span, "op_var")
                        }
                        DocEntry::Op(d, _) => {
                            let crate::ast::OpBody::Normal { pattern, .. } = &d.body;
                            pattern.iter().find_map(|part| match part {
                                crate::ast::OpPart::Token { span, .. } => Some(*span),
                                _ => None,
                            })
                        }
                        _ => crate::tokens::find_name_after_kw(tokens, span, entry.kind(), name),
                    })
                    .unwrap_or(span);
                let private = private.as_ref().filter(|d| d.name == name);
                let (head, kind, removal) = private.map_or_else(
                    || (head, kind, Vec::new()),
                    |d| (d.name_span, d.kind, d.removals.clone()),
                );
                let owner = declarations.len();
                declaration_spans.push(span);
                declarations.push(Declaration {
                    name: name.to_owned(),
                    head,
                    visibility: entry.visibility().clone(),
                    kind: Cow::Borrowed(kind),
                    removal,
                    diagnose_private: private.is_some(),
                });
                let visibility = entry.visibility();
                let members = match &entry {
                    DocEntry::Newtype(nominal, _) => {
                        Some([Some(&nominal.constructor), Some(&nominal.projector)])
                    }
                    DocEntry::LabelNominal { labels, entry, .. } => {
                        if let Some(alias) = &labels.type_alias_name {
                            // The written alias includes this compact nominal in its RHS.
                            if let Some(alias_owner) = declarations[item_start..=owner]
                                .iter()
                                .position(|d| &d.name == alias)
                            {
                                edges.push((
                                    item_start + alias_owner,
                                    module_name.clone(),
                                    name.to_owned(),
                                ));
                            }
                        }
                        Some([
                            entry.members.as_ref().map(|m| &m.constructor),
                            entry.members.as_ref().map(|m| &m.projector),
                        ])
                    }
                    _ => None,
                };
                if let Some(members) = members {
                    for ((role, kind), written) in [("mk", "constructor"), ("get", "projector")]
                        .into_iter()
                        .zip(members)
                    {
                        let effective = written.map_or_else(
                            || visibility.clone(),
                            |m: &TypeMember| intersect_visibility(visibility, &m.vis),
                        );
                        let member_head = written
                            .and_then(|m| {
                                crate::tokens::find_last_ident_in_span(tokens, m.span, role)
                            })
                            .unwrap_or(head);
                        edges.push((declarations.len(), module_name.clone(), name.to_owned()));
                        declaration_spans.push(member_head);
                        declarations.push(Declaration {
                            name: format!("{name}.{role}"),
                            head: member_head,
                            visibility: effective,
                            kind: Cow::Borrowed(kind),
                            removal: Vec::new(),
                            diagnose_private: false,
                        });
                    }
                }
            }
            if let Item::RecGroup(group, _) = item
                && let (Some(first), Some(last)) = (group.loop_path.first(), group.loop_path.last())
            {
                drivers.push((
                    Span::new(first.span.start, last.span.end),
                    item_start..declarations.len(),
                ));
            }
        }
        Self {
            path: file.to_owned(),
            owners: DeclarationOwners::new(declaration_spans),
            graph: ModuleWarningGraph {
                module: module_name,
                module_path: module.path.clone(),
                declarations,
                edges,
                member_edges: Vec::new(),
                uncertain_docs,
            },
            drivers,
            warnings: Vec::new(),
        }
    }

    pub(crate) fn into_facts(self) -> ModuleWarningFacts {
        let ModuleWarningGraph {
            module,
            module_path,
            member_edges,
            declarations,
            edges,
            uncertain_docs,
        } = self.graph;
        ModuleWarningFacts {
            graph: ModuleWarningGraph {
                module,
                module_path,
                member_edges,
                declarations: declarations
                    .into_iter()
                    .map(|declaration| Declaration {
                        name: declaration.name,
                        head: declaration.head,
                        visibility: declaration.visibility,
                        kind: declaration.kind,
                        removal: !declaration.removal.is_empty(),
                        diagnose_private: declaration.diagnose_private,
                    })
                    .collect(),
                edges,
                uncertain_docs,
            },
            warnings: self
                .warnings
                .into_iter()
                .map(|warning| {
                    debug_assert_eq!(warning.file_path, self.path);
                    ModuleWarning::from_source(warning)
                })
                .collect(),
        }
    }

    fn owner(&self, span: Span) -> Option<usize> {
        self.owners.owner(span)
    }

    pub(super) fn reference(
        &mut self,
        source: Span,
        module: Option<&str>,
        name: &str,
        member: Option<&str>,
    ) {
        if let Some(owner) = self.owner(source) {
            let provider = module.unwrap_or(&self.graph.module);
            self.graph
                .edges
                .push((owner, provider.to_owned(), name.to_owned()));
            if let Some(member) = member {
                self.graph.member_edges.push((
                    owner,
                    provider.to_owned(),
                    name.to_owned(),
                    member.to_owned(),
                ));
            }
        } else if let Some((_, owners)) = self
            .drivers
            .iter()
            .find(|(driver, _)| driver.start <= source.start && source.end <= driver.end)
        {
            for owner in owners.clone() {
                self.graph.edges.push((
                    owner,
                    module.unwrap_or(&self.graph.module).to_owned(),
                    name.to_owned(),
                ));
            }
        }
    }

    pub(super) fn recursive_calls(&mut self, member: crate::tokens::RecMemberTokenFact) {
        let owner = self
            .owner(member.name_span)
            .expect("checked recursive member has a declaration");
        debug_assert_eq!(self.graph.declarations[owner].name, member.name);
        self.graph.edges.extend(
            member
                .calls
                .into_iter()
                .map(|(target, _)| (owner, self.graph.module.clone(), target)),
        );
    }

    pub(super) fn local_operator(&mut self, source: Span, target: Span) {
        if let (Some(owner), Some(target)) = (self.owner(source), self.owner(target)) {
            self.graph.edges.push((
                owner,
                self.graph.module.clone(),
                self.graph.declarations[target].name.clone(),
            ));
        }
    }
}

#[cfg(feature = "lsp")]
pub(super) fn finish_package_warnings(
    modules: Vec<ModuleWarnings>,
    aliases: impl FnOnce() -> IdentityAliasNewtypeIndex,
) -> Vec<SourceWarning> {
    finish_warnings(
        modules
            .into_iter()
            .map(|m| (m.path, m.graph, m.warnings))
            .collect(),
        aliases,
        |edits| !edits.is_empty(),
        |file, warning, removal| SourceWarning {
            file_path: file.to_owned(),
            span: warning.span,
            declaration: warning.declaration,
            kind: warning.kind,
            message: warning.message,
            fixes: warning
                .hint
                .zip(removal)
                .map(|(hint, edits)| Fix::machine_applicable(hint, edits))
                .into_iter()
                .collect(),
        },
        |warning| (warning.span.start, warning.span.end, warning.kind),
    )
    .into_iter()
    .flat_map(|(_, warnings)| warnings)
    .collect()
}

pub(super) fn finish_package_warning_facts(
    modules: Vec<(PathBuf, ModuleWarningFacts)>,
    aliases: impl FnOnce() -> IdentityAliasNewtypeIndex,
) -> Vec<(PathBuf, Vec<ModuleWarning>)> {
    finish_warnings(
        modules
            .into_iter()
            .map(|(path, m)| (path, m.graph, m.warnings))
            .collect(),
        aliases,
        |removable| *removable,
        |_, warning, _| warning,
        |warning| (warning.span.start, warning.span.end, warning.kind),
    )
}

fn finish_warnings<R, W>(
    mut modules: Vec<(PathBuf, ModuleWarningGraph<R>, Vec<W>)>,
    aliases: impl FnOnce() -> IdentityAliasNewtypeIndex,
    can_remove: impl Fn(&R) -> bool,
    render: impl Fn(&Path, ModuleWarning, Option<R>) -> W,
    sort_key: impl Fn(&W) -> (u32, u32, SourceWarningKind),
) -> Vec<(PathBuf, Vec<W>)> {
    let aliases = modules
        .iter()
        .any(|(_, module, _)| !module.member_edges.is_empty())
        .then(aliases);
    let mut ids = HashMap::new();
    let mut offset = 0;
    for (_, module, _) in &modules {
        for (index, declaration) in module.declarations.iter().enumerate() {
            ids.insert(
                (module.module.as_str(), declaration.name.as_str()),
                offset + index,
            );
        }
        offset += module.declarations.len();
    }
    let mut graph = DeclarationGraph::new(offset);
    let mut offset = 0;
    for (_, module, _) in &modules {
        for (index, declaration) in module.declarations.iter().enumerate() {
            let externally_live = match &declaration.visibility {
                Visibility::Public => true,
                Visibility::Private => module.uncertain_docs,
                Visibility::PublicIn(_) => modules.iter().any(|(_, other, _)| {
                    other.uncertain_docs && is_visible(&declaration.visibility, &other.module_path)
                }),
            };
            if externally_live {
                graph.add_root(offset + index);
            }
        }
        for (owner, provider, name) in &module.edges {
            if let Some(target) = ids.get(&(provider.as_str(), name.as_str())) {
                graph.add_dependency(offset + owner, *target);
            }
        }
        if let Some(aliases) = &aliases {
            for (owner, provider, name, member) in &module.member_edges {
                let (provider, name) = aliases
                    .terminal_key(provider, name)
                    .map_or((provider, name), |(module, name)| (module, name));
                let name = format!("{name}.{member}");
                if let Some(target) = ids.get(&(provider.as_str(), name.as_str())) {
                    graph.add_dependency(offset + owner, *target);
                }
            }
        }
        offset += module.declarations.len();
    }
    let live = graph.reachable();
    let mut index = 0;
    for (path, module, warnings) in &mut modules {
        for declaration in module.declarations.drain(..) {
            let id = index;
            index += 1;
            if live[id] || declaration.name.starts_with('_') {
                continue;
            }
            let (kind, label) = match declaration.visibility {
                Visibility::Private if declaration.diagnose_private => {
                    (SourceWarningKind::UnusedPrivateDeclaration, "private")
                }
                Visibility::Private => continue,
                Visibility::PublicIn(_) => {
                    (SourceWarningKind::UnusedScopedDeclaration, "scoped-public")
                }
                Visibility::Public => continue,
            };
            let removal = (!graph.has_surviving_reference(id) && can_remove(&declaration.removal))
                .then_some(declaration.removal);
            let warning = ModuleWarning {
                span: declaration.head,
                hint: removal
                    .as_ref()
                    .map(|_| format!("Remove transitively unused {label} {}", declaration.kind)),
                message: format!(
                    "{label} {} `{}` is transitively unused",
                    declaration.kind, declaration.name
                ),
                declaration: Some(declaration.name),
                kind,
            };
            warnings.push(render(path, warning, removal));
        }
        warnings.sort_by_key(&sort_key);
    }
    modules.sort_by(|(left, _, _), (right, _, _)| left.cmp(right));
    modules
        .into_iter()
        .map(|(path, _, warnings)| (path, warnings))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "surface")]
    #[test]
    fn decoded_warning_facts_reject_foreign_module_owners_and_spans() {
        let source = "mod main; fn unused() { () } // café";
        let module = crate::pass::parser::parse(source).unwrap();
        let facts = super::super::module_warnings(
            Path::new("main.kio"),
            &module,
            source,
            std::iter::empty(),
            || false,
        )
        .unwrap()
        .into_facts();
        let bytes = postcard::to_allocvec(&facts).unwrap();
        let mut decoded: ModuleWarningFacts = postcard::from_bytes(&bytes).unwrap();
        assert!(decoded.matches_source("main", &module.path, source));
        assert!(!decoded.matches_source("other", &module.path, source));

        decoded.graph.edges.push((
            decoded.graph.declarations.len(),
            "main".to_owned(),
            "unused".to_owned(),
        ));
        assert!(!decoded.matches_source("main", &module.path, source));
        decoded.graph.edges.pop();
        let inside_char = source.find('é').unwrap() as u32 + 1;
        decoded.graph.declarations[0].head = Span::new(inside_char, inside_char);
        assert!(!decoded.matches_source("main", &module.path, source));
    }

    #[test]
    fn declaration_owner_matches_the_narrowest_containing_span_in_declaration_order() {
        let spans = [
            Span::new(4, 8),
            Span::new(1, 16),
            Span::new(6, 12),
            Span::new(4, 8),
            Span::new(16, 16),
            Span::new(7, 11),
        ];
        let owners = DeclarationOwners::new(spans);
        for start in 0..=17 {
            for end in start..=17 {
                let expected = spans
                    .iter()
                    .enumerate()
                    .filter(|(_, span)| span.start <= start && end <= span.end)
                    .min_by_key(|(_, span)| span.end - span.start)
                    .map(|(index, _)| index);
                assert_eq!(
                    owners.owner(Span::new(start, end)),
                    expected,
                    "reference {start}..{end}"
                );
            }
        }
    }

    #[test]
    fn declaration_owner_bounds_the_scan_for_disjoint_declarations() {
        let owners =
            DeclarationOwners::new((0..4096).map(|index| Span::new(index * 10, index * 10 + 9)));
        let reference = Span::new(20_481, 20_482);
        assert_eq!(owners.candidates(reference).len(), 1);
        assert_eq!(owners.owner(reference), Some(2048));
    }
}
