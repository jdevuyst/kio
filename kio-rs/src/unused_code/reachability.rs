//! Reachability through source declarations in the selected package.
use super::{DeclarationGraph, SourceWarning, SourceWarningKind, private_declaration};
use crate::ast::{Item, Module, ModulePath, TypeMember, Visibility};
use crate::doc_entry::{DocEntry, documented_entries_for_item};
use crate::error::{Fix, FixEdit};
use crate::pass::lexer::Token;
use crate::pass::resolve::{IdentityAliasNewtypeIndex, intersect_visibility, is_visible};
use crate::span::Span;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct Declaration {
    name: String,
    span: Span,
    head: Span,
    visibility: Visibility,
    kind: &'static str,
    removal: Vec<FixEdit>,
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

pub(crate) struct ModuleWarnings {
    path: PathBuf,
    module: String,
    module_path: ModulePath,
    drivers: Vec<(Span, std::ops::Range<usize>)>,
    member_edges: Vec<(usize, String, String, String)>,
    declarations: Vec<Declaration>,
    owners: DeclarationOwners,
    edges: Vec<(usize, String, String)>,
    uncertain_docs: bool,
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
        let mut edges = Vec::new();
        let mut drivers = Vec::new();
        let module_name = module.path.segments.join("/");
        for item in &module.items {
            let item_start = declarations.len();
            let private = private_declaration(source, tokens, item);
            if let Item::Equiv(e, _) = item {
                declarations.push(Declaration {
                    name: format!("equiv {}", e.name),
                    span: e.meta.span,
                    head: e.name_span,
                    visibility: Visibility::Public,
                    kind: "equiv",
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
                declarations.push(Declaration {
                    name: name.to_owned(),
                    span,
                    head,
                    visibility: entry.visibility().clone(),
                    kind,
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
                        declarations.push(Declaration {
                            name: format!("{name}.{role}"),
                            span: member_head,
                            head: member_head,
                            visibility: effective,
                            kind,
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
            module: module_name,
            module_path: module.path.clone(),
            owners: DeclarationOwners::new(declarations.iter().map(|declaration| declaration.span)),
            declarations,
            edges,
            drivers,
            member_edges: Vec::new(),
            uncertain_docs,
            warnings: Vec::new(),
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
            let provider = module.unwrap_or(&self.module);
            self.edges
                .push((owner, provider.to_owned(), name.to_owned()));
            if let Some(member) = member {
                self.member_edges.push((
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
                self.edges.push((
                    owner,
                    module.unwrap_or(&self.module).to_owned(),
                    name.to_owned(),
                ));
            }
        }
    }

    pub(super) fn recursive_calls(&mut self, member: crate::tokens::RecMemberTokenFact) {
        let owner = self
            .owner(member.name_span)
            .expect("checked recursive member has a declaration");
        debug_assert_eq!(self.declarations[owner].name, member.name);
        self.edges.extend(
            member
                .calls
                .into_iter()
                .map(|(target, _)| (owner, self.module.clone(), target)),
        );
    }

    pub(super) fn local_operator(&mut self, source: Span, target: Span) {
        if let (Some(owner), Some(target)) = (self.owner(source), self.owner(target)) {
            self.edges.push((
                owner,
                self.module.clone(),
                self.declarations[target].name.clone(),
            ));
        }
    }
}

pub(crate) fn finish_package_warnings(
    modules: Vec<ModuleWarnings>,
    aliases: impl FnOnce() -> IdentityAliasNewtypeIndex,
) -> Vec<SourceWarning> {
    let aliases = modules
        .iter()
        .any(|module| !module.member_edges.is_empty())
        .then(aliases);
    let mut ids = HashMap::new();
    let mut offset = 0;
    for module in &modules {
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
    for module in &modules {
        for (index, declaration) in module.declarations.iter().enumerate() {
            let externally_live = match &declaration.visibility {
                Visibility::Public => true,
                Visibility::Private => module.uncertain_docs,
                Visibility::PublicIn(_) => modules.iter().any(|other| {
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
    let mut warnings = Vec::new();
    let mut index = 0;
    for module in modules {
        warnings.extend(module.warnings);
        for declaration in module.declarations {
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
            let fixes = if graph.has_surviving_reference(id) || declaration.removal.is_empty() {
                Vec::new()
            } else {
                vec![Fix::machine_applicable(
                    format!("Remove transitively unused {label} {}", declaration.kind),
                    declaration.removal,
                )]
            };
            warnings.push(SourceWarning {
                file_path: module.path.clone(),
                span: declaration.head,
                message: format!(
                    "{label} {} `{}` is transitively unused",
                    declaration.kind, declaration.name
                ),
                declaration: Some(declaration.name),
                kind,
                fixes,
            });
        }
    }
    warnings.sort_by(|a, b| {
        (&a.file_path, a.span.start, a.span.end, a.kind).cmp(&(
            &b.file_path,
            b.span.start,
            b.span.end,
            b.kind,
        ))
    });
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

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
