//! A prompt binding uses ordinary Kio let inference. Its initializer is
//! checked at the declaration site, outside the scope of any later caller.

use super::super::{commands, expr_query, session::Session};
use super::locations::Expansion;
use crate::ast::{Expr, ImportKind, Item, Lowered, Module, Type};
use crate::pass::parser::parse;
use crate::scope_walk::SourceBindingIndex;
use crate::tokens::source_dependencies;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) struct Binding {
    pub name: String,
    pub statement: String,
    pub name_start: usize,
}

impl Binding {
    /// A complete statement must occupy exactly one let node. A call such
    /// as let(()) is still an expression, as it is in a source file.
    pub(super) fn parse(input: &str) -> Option<Self> {
        let prefix = "mod scratch;\nfn probe() {\n";
        let wrapped = format!("{prefix}{input}\n()\n}}\n");
        let module = parse(&wrapped).ok()?;
        let [Item::FnDef(function)] = module.items.as_slice() else {
            return None;
        };
        let Expr::Let {
            name,
            name_span,
            body,
            pattern: None,
            ..
        } = &function.body
        else {
            return None;
        };
        if name == "_"
            || !matches!(body.as_ref(), Expr::Unit { .. })
            || (body.span().start as usize) < prefix.len() + input.len()
        {
            return None;
        }
        Some(Self {
            name: name.clone(),
            statement: input.to_owned(),
            name_start: name_span.start as usize - prefix.len(),
        })
    }

    /// For ordering purposes the binder introduces one value and its
    /// initializer is a normal function body. This is never evaluated.
    pub(super) fn declaration(&self) -> String {
        format!("fn {}() {{\n{}\n()\n}}", self.name, self.statement)
    }

    pub(super) fn check(
        &self,
        scope: &mut Session,
        probe: &str,
    ) -> Result<(&'static str, String), String> {
        let result = expr_query::query_expr_for_repl(scope, probe)
            .map_err(|e| commands::render_expr_error(&e))?;
        let purity = expr_query::query_expr_purity_for_repl(scope, probe)
            .map_err(|e| commands::render_expr_error(&e))?;
        let modifier = match purity {
            expr_query::PurityVerdict::Pure => "pure ",
            expr_query::PurityVerdict::Impure => "",
        };
        let current = scope.current().expect("the query has a current module");
        let module = &scope
            .module(current)
            .expect("the checked scratch module is present")
            .module;
        let mut ty = result.ty;
        respell_type(&mut ty, current, module, None);
        let rendered = crate::pass::typecheck_core::display_type(&ty);
        Ok((modifier, rendered))
    }
}

impl Session {
    /// Preserve the usual canonical paths for saved modules. Only the
    /// scratch key is private to this snapshot and has to be projected.
    pub(in crate::repl_core) fn displayed_type(&self, ty: &Type<Lowered>) -> String {
        use crate::pass::typecheck_core::display_type;
        if let Some(key) = self.scratch_key()
            && let Some(current) = self.current()
            && let Some(entry) = self.module(current)
        {
            let mut shown = ty.clone();
            respell_type(&mut shown, current, &entry.module, Some(key));
            display_type(&shown)
        } else {
            display_type(ty)
        }
    }
}

/// The checker uses the provider's canonical path. Spell that same type
/// through its existing import when checking the completed declaration.
fn respell_type(ty: &mut Type<Lowered>, current: &str, module: &Module, only: Option<&str>) {
    match ty {
        Type::Unit { .. } | Type::Bottom { .. } | Type::Infer { .. } | Type::Goal { .. } => {}
        Type::Function {
            param: left,
            ret: right,
            ..
        }
        | Type::Product { left, right, .. }
        | Type::Sum { left, right, .. } => {
            respell_type(left, current, module, only);
            respell_type(right, current, module, only);
        }
        Type::Forall { body, .. } => respell_type(body, current, module, only),
        Type::Path { segments, args, .. } => {
            for ty in args {
                respell_type(ty, current, module, only);
            }
            let Some((last, owner)) = segments.split_last() else {
                return;
            };
            if owner.is_empty() {
                return;
            }
            let owner = owner
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join("/");
            let mut last = last.clone();
            if only.is_some_and(|key| key != owner) {
                return;
            }
            if owner == current {
                *segments = vec![last];
                return;
            }
            for import in &module.imports {
                match &import.kind {
                    ImportKind::Qualified { path, alias, .. }
                        if commands::module_path_key(path) == owner =>
                    {
                        let mut alias_segment = segments[0].clone();
                        alias_segment.name = alias.clone();
                        *segments = vec![alias_segment, last];
                        return;
                    }
                    ImportKind::Selective { from, items }
                        if commands::module_path_key(from) == owner =>
                    {
                        if let Some(local) = items
                            .iter()
                            .find(|item| item.as_name() == Some(last.name.as_str()))
                            .and_then(|item| item.as_local_name())
                        {
                            last.name = local.to_owned();
                            *segments = vec![last];
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

/// An entered module can refer to a prompt value only through a written
/// scratch alias. A parameter with that name still shadows the alias.
pub(super) fn read_imported(module: &Module, body: &str, session: &Session) -> String {
    let original = crate::pretty::pretty_module(module);
    expand(&original, body, true, |_, index, reference, _| {
        session.is_value(&reference.path)
            && matches!(
                index.origin(reference),
                Some(crate::scope_walk::CandidateOrigin::QualifiedImport(_))
            )
    })
    .text
}

/// Insert calls only at references to the generated declarations. Lexical
/// binders, comments, strings and unrelated qualified names stay intact.
pub(super) fn read_bindings(
    original: &str,
    body: &str,
    bindings: &BTreeMap<String, super::Value>,
    expression: bool,
) -> Expansion {
    if bindings.is_empty() {
        return Expansion::unchanged(body);
    }
    expand(
        original,
        body,
        expression,
        |module, index, reference, start| {
            if !bindings.contains_key(&reference.path) {
                return false;
            }
            let Some((_, target)) = index.scratch_dependency(reference) else {
                return false;
            };
            let Item::FnDef(f) = &module.items[target] else {
                return false;
            };
            (f.meta.span.start as usize) < start && f.name == reference.path
        },
    )
}

fn expand(
    original: &str,
    body: &str,
    expression: bool,
    is_read: impl Fn(&Module, &SourceBindingIndex<'_>, &crate::tokens::SourceReference, usize) -> bool,
) -> Expansion {
    let (prefix, suffix) = if expression {
        ("fn probe() {\nlet _ = ", "\n;\n()\n}\n")
    } else {
        ("", "")
    };
    let joined = format!("{original}\n{prefix}{body}{suffix}\n");
    let start = original.len() + 1 + prefix.len();
    let Ok(module) = parse(&joined) else {
        return Expansion::unchanged(body);
    };
    let index = SourceBindingIndex::new(&module);
    let Ok(uses) = source_dependencies(&joined, &module) else {
        return Expansion::unchanged(body);
    };
    let sites: BTreeSet<_> = uses
        .iter()
        .filter_map(|reference| {
            let end = reference.span.end as usize;
            if (reference.span.start as usize) < start || end > start + body.len() {
                return None;
            }
            is_read(&module, &index, reference, start).then_some(end - start)
        })
        .collect();
    let mut expanded = body.to_owned();
    for &end in sites.iter().rev() {
        expanded.insert_str(end, "()");
    }
    Expansion {
        text: expanded,
        calls: sites.into_iter().collect(),
    }
}
