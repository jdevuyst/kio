//! Keep the source parameter list independent of the names needed in the body.

use crate::ast::{
    Expr, FnDef, Item, Meta, Module, PathSegment, Prime, SignatureParam, Type, Visibility,
};
use crate::pass::binder_presentation::BinderPresentation;
use crate::span::Span;
use std::collections::HashSet;

fn fresh(names: &mut HashSet<String>, base: &str) -> String {
    let name = crate::naming::fresh_name_with(base, |candidate| names.contains(candidate));
    names.insert(name.clone());
    name
}

fn path(name: &str, span: Span) -> Expr<Prime> {
    Expr::Path {
        occurrence: Default::default(),
        segments: vec![PathSegment::new(name.to_owned(), span)],
        meta: Meta::new(span),
        ext: (),
    }
}

/// An operator or macro can introduce a reference to a function hidden
/// by a parameter. Alpha normalization kept those two names distinct.
/// Keep that body intact and restore the written name in a fresh scope.
/// Both the in-memory package and the printed Kio' must carry the name.
pub(super) fn preserve_parameters(
    module: &mut Module<Prime>,
    owner: &str,
    presentation: &BinderPresentation,
) {
    let mut changed = Vec::new();
    for (index, item) in module.items.iter().enumerate() {
        let Item::FnDef(def) = item else { continue };
        if !def.vis.is_exported() {
            continue;
        }
        let original = |v: &crate::ast::Param<Prime>| {
            presentation
                .source_name(owner, v.meta.span, &v.name)
                .filter(|s| *s != v.name && crate::naming::is_value_name(s))
        };
        if !def.sig.value_params().any(|v| original(v).is_some()) {
            continue;
        }
        let mut sig = def.sig.clone();
        for param in &mut sig.params {
            if let SignatureParam::Value(v) = param
                && let Some(source) = original(v)
            {
                v.name = source.to_owned();
            }
        }
        // An earlier stage can bind the same name as a later one.
        let mut ret = def.ret.clone();
        crate::pass::alpha_normalize::normalize_forwarding_signature(
            &mut sig,
            &mut ret,
            def.meta.span,
        );
        if sig
            .value_params()
            .map(|p| &p.name)
            .ne(def.sig.value_params().map(|p| &p.name))
        {
            changed.push((index, sig, ret));
        }
    }
    if changed.is_empty() {
        return;
    }
    let mut used = crate::pass::visit_mut::reserved_module_names(module, true);
    for (_, sig, _) in &changed {
        used.extend(sig.value_params().map(|p| p.name.clone()));
    }
    let mut items = Vec::with_capacity(module.items.len() + changed.len());
    let mut pending = changed.into_iter().peekable();
    for (index, item) in std::mem::take(&mut module.items).into_iter().enumerate() {
        let Some((_, sig, ret)) = pending.next_if(|(i, ..)| *i == index) else {
            items.push(item);
            continue;
        };
        let Item::FnDef(mut worker) = item else {
            unreachable!("only public functions were selected")
        };
        // The caller evaluates every argument at its public type. A wildcard
        // binds no value the body can read, so its private slot needs only
        // Unit. Giving it a name in the public signature would change drafts.
        for param in &mut worker.sig.params {
            if let SignatureParam::Value(v) = param
                && v.binding_name().is_none()
            {
                v.ty = Some(Type::Unit {
                    meta: Meta::new(v.meta.span),
                });
            }
        }
        let private = fresh(
            &mut used,
            &format!("{}_body", worker.name.trim_end_matches('_')),
        );
        let public = FnDef {
            name: std::mem::replace(&mut worker.name, private),
            vis: std::mem::replace(&mut worker.vis, Visibility::Private),
            doc: worker.doc.take(),
            purity: worker.purity,
            body: sig.forward_call(
                path(&worker.name, worker.meta.span),
                worker.meta.span,
                || {
                    Some(Expr::Unit {
                        source_trivia: (),
                        occurrence: Default::default(),
                        meta: Meta::new(worker.meta.span),
                    })
                },
            ),
            sig,
            ret,
            ret_elided: (),
            meta: worker.meta.clone(),
        };
        items.push(Item::FnDef(worker));
        items.push(Item::FnDef(public));
    }
    module.items = items;
}
