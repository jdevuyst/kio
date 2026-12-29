//! Phase-independent validation of `rec(loop)` declaration headers.

use crate::ast::{Kind, Phase, RecGroup, SignatureParam, Type, TypeParam};
use crate::error::Error;
use crate::span::Span;

#[cfg(any(feature = "surface", feature = "cli"))]
pub(crate) fn validate<P: Phase>(group: &RecGroup<P>) -> Result<(), Error> {
    let mut seen: std::collections::HashMap<&str, Span> = std::collections::HashMap::new();
    for member in &group.members {
        if let Some(first_span) = seen.get(member.name.as_str()) {
            return Err(Error::name_res(
                member.meta.span,
                format!("duplicate recursive member `{}`", member.name),
            )
            .with_secondary(
                *first_span,
                format!("`{}` first declared here", member.name),
            ));
        }
        seen.insert(member.name.as_str(), member.meta.span);
    }
    let first = group.members.first().expect("non-empty rec group");
    let first_type_params = signature_type_params(&first.sig.params);
    let first_ret = &first.ret;
    for member in &group.members {
        for tp in signature_type_params(&member.sig.params) {
            if tp.effective_kind() != Kind::Star {
                let error = Error::type_(
                    tp.span,
                    format!(
                        "`rec(loop)` can only pack ordinary type parameters, but `{}` stands for {}",
                        tp.name,
                        tp.effective_kind()
                    ),
                )
                .with_help(
                    "recursive loop state stores only ordinary types in its existential parameters",
                );
                return Err(error);
            }
        }
    }
    for member in group.members.iter().skip(1) {
        let member_type_params = signature_type_params(&member.sig.params);
        let mismatch = first_type_params
            .iter()
            .zip(&member_type_params)
            .position(|(a, b)| a.name != b.name || a.kind != b.kind)
            .unwrap_or(first_type_params.len().min(member_type_params.len()));
        if mismatch < first_type_params.len().max(member_type_params.len()) {
            let expected = first_type_params.get(mismatch);
            let actual = member_type_params.get(mismatch);
            let label = expected.map_or_else(
                || format!("`{}` has no type parameter at this position", first.name),
                |param| format!("`{}` declares `{}` here", first.name, param.name),
            );
            let help = if first_type_params.is_empty() {
                format!(
                    "like `{}`, `{}` must have no type parameters",
                    first.name, member.name
                )
            } else if let (Some(want), Some(have)) = (expected, actual)
                && first_type_params.len() == member_type_params.len()
                && first_type_params[mismatch + 1..]
                    .iter()
                    .zip(&member_type_params[mismatch + 1..])
                    .all(|(a, b)| a.name == b.name && a.kind == b.kind)
                && !member_type_params.iter().any(|p| p.name == want.name)
            {
                format!(
                    "in `{}`, rename `{}` and its uses to `{}` to match `{}` if that name is free",
                    member.name, have.name, want.name, first.name
                )
            } else {
                let names = first_type_params
                    .iter()
                    .map(|p| format!("`{}`", p.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "declare the type parameters of `{}` in the same order as `{}` ({names}) and update their uses",
                    member.name, first.name
                )
            };
            return Err(Error::parse(
                actual.map_or(member.meta.span, |p| p.span),
                "`rec(loop)` mutual-recursion members must declare the same type parameters in the same order",
            )
            .with_secondary(expected.map_or(first.meta.span, |p| p.span), label)
            .with_help(help).requiring_current_fixes());
        }
        if !type_shape_eq(first_ret, &member.ret) {
            return Err(Error::parse(
                member.ret.span(),
                "`rec(loop)` mutual-recursion members must have the same return type",
            )
            .with_secondary(first_ret.span(), "the first member's return type is here"));
        }
    }
    for member in &group.members {
        for value in member.sig.params.iter().filter_map(|param| match param {
            SignatureParam::Type(_) => None,
            SignatureParam::Value(value) => Some(value),
        }) {
            if value.ty.is_none() {
                return Err(Error::parse(
                    value.meta.span,
                    "`rec(loop)` value parameters must have type annotations",
                )
                .with_help(
                    "the recursion lowering builds an explicit loop-state type; annotate \
                     the parameter, e.g. `x: T`",
                ));
            }
        }
    }
    Ok(())
}

#[cfg(all(feature = "lsp", feature = "surface"))]
pub(crate) fn parameter_fix(primary: Span, source: &str) -> Option<crate::error::Fix> {
    use crate::error::{Fix, FixEdit};
    use crate::tokens::SourceNameKind;
    use std::collections::{HashMap, HashSet};

    // Focused checking can fail on a projected header before forcing any
    // bodies. Only offer the edit from the complete, original module.
    let module = crate::pass::parser::parse_module_file(source).ok()?.module;
    let group = module.items.iter().find_map(|item| match item {
        crate::ast::Item::RecGroup(group, _)
            if group.meta.span.start <= primary.start && primary.end <= group.meta.span.end =>
        {
            Some(group)
        }
        _ => None,
    })?;
    let first = group.members.first()?;
    let expected = signature_type_params(&first.sig.params);
    if expected
        .iter()
        .map(|p| &p.name)
        .collect::<HashSet<_>>()
        .len()
        != expected.len()
    {
        return None;
    }
    let facts = crate::tokens::recursive_member_facts(source, &module, &mut |_| {}).ok()?;
    let mut edits = Vec::new();
    let mut owns_primary = false;
    for member in group.members.iter().skip(1) {
        let params = signature_type_params(&member.sig.params);
        if params.len() != expected.len() {
            return None;
        }
        let mut names = HashSet::new();
        let mut renames = HashMap::new();
        for (old, new) in params.iter().zip(&expected) {
            if old.kind != new.kind || !names.insert(&old.name) {
                return None;
            }
            if old.name == new.name {
                continue;
            }
            owns_primary |= old.span == primary;
            let span = *facts.type_parameters.get(&old.span)?;
            if source.get(span.start as usize..span.end as usize)? != old.name {
                return None;
            }
            edits.push(FixEdit::new(span, new.name.clone()));
            renames.insert(old.span, new.name.as_str());
        }
        if renames.is_empty() {
            continue;
        }
        let owner = member.meta.span;
        for reference in &facts.references {
            let span = reference.span;
            if span.start < owner.start
                || span.end > owner.end
                || reference.kind != SourceNameKind::Type
                || reference.declaration
                || reference.path.contains('.')
            {
                continue;
            }
            let binding = |name| crate::scope_walk::type_parameter_at(&module, span.start, name);
            if let Some(target) = binding(&reference.path).and_then(|b| renames.get(&b)) {
                // Swapping two member parameters is simultaneous. A nested
                // parameter with the target spelling would capture this use.
                if binding(target).is_some_and(|b| !renames.contains_key(&b)) {
                    return None;
                }
                if source.get(span.start as usize..span.end as usize)? != reference.path {
                    return None;
                }
                edits.push(FixEdit::new(span, *target));
            } else if renames.values().any(|name| *name == reference.path) {
                // A newly introduced parameter must not capture a free type.
                return None;
            }
        }
    }
    edits.sort_by_key(|edit| edit.span.start);
    edits.dedup();
    owns_primary.then(|| {
        Fix::maybe_incorrect(
            format!("Match the type parameters of `{}`", first.name),
            edits,
        )
    })
}

fn signature_type_params<P: Phase>(params: &[SignatureParam<P>]) -> Vec<TypeParam> {
    params
        .iter()
        .filter_map(|param| match param {
            SignatureParam::Type(param) => Some(param.clone()),
            SignatureParam::Value(_) => None,
        })
        .collect()
}

fn type_shape_eq<P: Phase>(a: &Type<P>, b: &Type<P>) -> bool {
    match (a, b) {
        (
            Type::Path {
                segments: a_segments,
                args: a_args,
                ..
            },
            Type::Path {
                segments: b_segments,
                args: b_args,
                ..
            },
        ) => {
            a_segments
                .iter()
                .map(|segment| segment.as_str())
                .eq(b_segments.iter().map(|segment| segment.as_str()))
                && a_args.len() == b_args.len()
                && a_args.iter().zip(b_args).all(|(a, b)| type_shape_eq(a, b))
        }
        (Type::Unit { .. }, Type::Unit { .. }) | (Type::Bottom { .. }, Type::Bottom { .. }) => true,
        (
            Type::Function {
                param: a_param,
                ret: a_ret,
                ..
            },
            Type::Function {
                param: b_param,
                ret: b_ret,
                ..
            },
        ) => type_shape_eq(a_param, b_param) && type_shape_eq(a_ret, b_ret),
        (
            Type::Product {
                left: a_left,
                right: a_right,
                ..
            }
            | Type::Sum {
                left: a_left,
                right: a_right,
                ..
            },
            Type::Product {
                left: b_left,
                right: b_right,
                ..
            }
            | Type::Sum {
                left: b_left,
                right: b_right,
                ..
            },
        ) if std::mem::discriminant(a) == std::mem::discriminant(b) => {
            type_shape_eq(a_left, b_left) && type_shape_eq(a_right, b_right)
        }
        (
            Type::Forall {
                param: a_param,
                body: a_body,
                ..
            },
            Type::Forall {
                param: b_param,
                body: b_body,
                ..
            },
        ) => {
            a_param.name == b_param.name
                && a_param.kind == b_param.kind
                && type_shape_eq(a_body, b_body)
        }
        (Type::Infer { .. }, Type::Infer { .. }) => true,
        _ => false,
    }
}

#[cfg(all(test, feature = "surface"))]
#[test]
fn recursive_parameter_diagnostic_pairs_the_first_different_binders() {
    for (expected, actual, left, right) in [
        ("[A]", "[B]", "A", "B"),
        ("[A][B]", "[A][C]", "B", "C"),
        ("[A][B]", "[B][A]", "A", "B"),
        ("[A][B]", "[C][D]", "A", "C"),
    ] {
        let source = format!(
            "mod m; rec(loop) {{ fn one{expected}() {{ () }}; fn two{actual}() {{ () }} }}"
        );
        let mut module = crate::pass::parser::parse(&source).unwrap();
        let crate::ast::Item::RecGroup(group, _) = module.items.pop().unwrap() else {
            panic!("recursive group")
        };
        let error = validate(&group).unwrap_err();
        let text = |span: Span| &source[span.start as usize..span.end as usize];
        assert_eq!(text(error.diag().0), format!("[{right}]"));
        let diagnostic = error.diagnostic();
        assert_eq!(text(diagnostic.secondary()[0].span), format!("[{left}]"));
        let help = diagnostic.help().unwrap();
        if actual == "[C][D]" || actual == "[B][A]" {
            assert!(
                help.contains("`A`, `B`") && !help.contains("rename"),
                "{help}"
            );
        }
        assert!(
            help.contains("two") && help.contains("one") && help.contains(left),
            "{help}"
        );
    }
}
