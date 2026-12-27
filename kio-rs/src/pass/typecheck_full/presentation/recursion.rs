//! Project checked recursive steps back onto the expressions that introduced
//! them. A state packet, its projections and the step can all share offsets
//! with a single source call.

use super::{PositionIndex, Type};
use crate::ast::{Expr, Item, Lowered, Module, TypeRecMember};
use crate::pass::typecheck_full::ResolvedBinder;
use crate::span::Span;
use std::collections::{HashMap, HashSet};

impl PositionIndex {
    pub(crate) fn project_recursive_members(
        &mut self,
        owner: &str,
        source: &str,
        module: &Module,
        lowered: &Module<Lowered>,
    ) -> Option<Vec<crate::tokens::RecMemberTokenFact>> {
        let mut headers = HashMap::new();
        let mut declarations = HashSet::new();
        let mut groups = Vec::new();
        for item in &module.items {
            if let Item::RecGroup(group, _) = item {
                declarations.insert(group.meta.span);
                groups.push(group.meta.span);
                for member in &group.members {
                    declarations.insert(member.meta.span);
                    headers.insert(member.name.as_str(), member);
                }
            }
        }
        if headers.is_empty() {
            return Some(vec![]);
        }
        let mut states = HashSet::new();
        for item in &lowered.items {
            match item {
                Item::FnDef(def) if headers.contains_key(def.name.as_str()) => {
                    let (sig, _) = crate::pass::binder_presentation::display_signature(def);
                    for param in sig.value_params() {
                        let span = param.meta.span;
                        if let Some(ty) = &param.ty
                            && let Some(text) = source.get(span.start as usize..span.end as usize)
                            && text.starts_with(&param.name)
                            && !param.name.is_empty()
                        {
                            let token = Span::new(span.start, span.start + param.name.len() as u32);
                            if let Some(ResolvedBinder::Local { name, .. }) =
                                self.binder_at(owner, token)
                                && *name == param.name
                            {
                                self.record_type(owner, token, ty.clone());
                            }
                        }
                    }
                }
                Item::Newtype(def) if declarations.contains(&def.name_span) => {
                    states.insert(def.name.as_str());
                }
                Item::TypeRecGroup(group) => {
                    for member in &group.members {
                        if let TypeRecMember::Newtype(def) = member
                            && declarations.contains(&def.name_span)
                        {
                            states.insert(def.name.as_str());
                        }
                    }
                }
                _ => {}
            }
        }
        let mut results = HashMap::new();
        let mut bodies = Vec::new();
        let facts = crate::tokens::recursive_member_facts(source, module, &mut |expr| match expr {
            Expr::RecCall {
                callee,
                stages,
                meta,
                ..
            } => {
                if let Some(member) = headers.get(callee.name.as_str())
                    && let Ok((span, ty)) = crate::pass::desugar::recursive_result(
                        member,
                        meta.span,
                        callee.span,
                        stages,
                    )
                {
                    results.insert(span.start, (span, ty));
                }
            }
            Expr::Let { body, meta, .. } => {
                bodies.push((meta.span, body.span()));
            }
            _ => {}
        })
        .ok()?;

        let in_group = |span: Span| {
            groups
                .iter()
                .any(|group| group.start <= span.start && span.end <= group.end)
        };
        let mut removed = Vec::new();
        self.types.retain(|(module, span), ty| {
            if module != owner {
                return true;
            }
            // Synthetic points can lie beyond the group or inside a later item.
            if span.start == span.end
                || declarations.contains(span)
                || results
                    .get(&span.start)
                    .is_some_and(|(call, _)| span.end < call.end)
            {
                removed.push(*span);
                return false;
            }
            if in_group(*span)
                && let Type::Sum { left, right, .. } = ty
                && state(left, owner, &states)
            {
                *ty = *right.clone();
            }
            true
        });
        for span in removed {
            let key = (owner.to_owned(), span);
            self.canonical_types.remove(&key);
            self.type_binders.remove(&key);
        }
        for (_, (span, ty)) in results {
            self.record_type(owner, span, ty);
        }
        // The continuation and the let can share a span. Publish the
        // result of the original body, starting with the innermost let.
        for (span, body) in bodies.into_iter().rev() {
            if let Some(ty) = self.type_at(owner, body) {
                let display = self.display_position_type(owner, body, ty);
                self.record_type(owner, span, display);
            }
        }
        // Lowering may share a step between members or introduce fresh
        // quantifiers. Each written binder still has its own lexical scope.
        for &span in facts.type_parameters.values() {
            if let Some(name) = source.get(span.start as usize..span.end as usize) {
                self.record_local_decl_with_binder(
                    owner,
                    name,
                    span,
                    ResolvedBinder::TypeParam {
                        name: name.to_owned(),
                        decl_span: Some(span),
                    },
                );
                self.record_type(
                    owner,
                    span,
                    Type::synth_path(vec![name.to_owned()], vec![], span),
                );
            }
        }
        for reference in facts.references {
            if reference.kind != crate::tokens::SourceNameKind::Type
                || reference.declaration
                || reference.path.contains('.')
            {
                continue;
            }
            let name = reference.path;
            let span = reference.span;
            if let Some(binding) = crate::scope_walk::type_parameter_at(module, span.start, &name)
                && let Some(&decl_span) = facts.type_parameters.get(&binding)
            {
                self.record_binder(
                    owner,
                    span,
                    ResolvedBinder::TypeParam {
                        name: name.clone(),
                        decl_span: Some(decl_span),
                    },
                );
                self.record_type(owner, span, Type::synth_path(vec![name], vec![], span));
            }
        }
        Some(facts.members)
    }
}

fn state(ty: &Type, owner: &str, names: &HashSet<&str>) -> bool {
    match ty {
        Type::Path { segments, .. } => {
            let Some((name, path)) = segments.split_last() else {
                return false;
            };
            names.contains(name.name.as_str())
                && (path.is_empty() || path.iter().map(|s| s.name.as_str()).eq(owner.split('/')))
        }
        Type::Sum { left, right, .. } => state(left, owner, names) && state(right, owner, names),
        _ => false,
    }
}
