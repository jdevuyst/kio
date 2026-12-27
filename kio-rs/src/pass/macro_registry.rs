//! User-macro raw-syntax reanchoring.
//!
//! A user macro's Kio' implementation is prepared once per macro,
//! while each distinct input shape is cached as a typed checked-term template.
//! Structured checked-term nodes reanchor themselves during replay; raw Kio'
//! leaves use this walker to move spans to the call site. The paths already
//! name resolved captures, including any aliases selected for the caller.

#[cfg(test)]
use crate::ast::Lowered;
use crate::span::Span;

#[cfg(test)]
type Expr = crate::ast::Expr<Lowered>;

#[cfg(test)]
fn reanchor_macro_template(template: &Expr, span: Span) -> Expr {
    reanchor_macro_expr(template, span)
}

pub(crate) fn reanchor_macro_template_pre_prime(
    template: &crate::ast::Expr<crate::pass::substitute::PrePrime>,
    span: Span,
) -> crate::ast::Expr<crate::pass::substitute::PrePrime> {
    reanchor_macro_expr(template, span)
}

fn reanchor_macro_expr<P>(expr: &crate::ast::Expr<P>, span: Span) -> crate::ast::Expr<P>
where
    P: crate::ast::Phase<ExprResolved = (), ParamPatternExt = (), FnExprCapabilities = ()> + Clone,
{
    let node_span = macro_template_span_at_call(expr.span(), span);
    match expr {
        crate::ast::Expr::Path { segments, ext, .. } => crate::ast::Expr::Path {
            occurrence: Default::default(),
            segments: segments
                .iter()
                .map(|segment| crate::ast::PathSegment::new(segment.name.clone(), node_span))
                .collect(),
            meta: crate::ast::Meta::new(node_span),
            ext: *ext,
        },
        crate::ast::Expr::Call {
            callee, args, ext, ..
        } => crate::ast::Expr::Call {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            diagnostic: Default::default(),
            callee: Box::new(reanchor_macro_expr(callee, span)),
            args: args
                .iter()
                .map(|arg| reanchor_macro_call_arg(arg, span))
                .collect(),
            meta: crate::ast::Meta::new(node_span),
            ext: *ext,
        },
        crate::ast::Expr::FnExpr {
            sig,
            ret_ty,
            body,
            caps,
            ..
        } => crate::ast::Expr::FnExpr {
            occurrence: Default::default(),
            sig: reanchor_macro_signature(sig, span),
            ret_ty: ret_ty.clone(),
            body: Box::new(reanchor_macro_expr(body, span)),
            meta: crate::ast::Meta::new(node_span),
            caps: *caps,
        },
        crate::ast::Expr::Let {
            name,
            name_span,
            ty,
            pattern,
            value: let_value,
            body,
            ..
        } => crate::ast::Expr::Let {
            occurrence: Default::default(),
            name: name.clone(),
            name_span: *name_span,
            ty: ty.clone(),
            pattern: *pattern,
            value: Box::new(reanchor_macro_expr(let_value, span)),
            body: Box::new(reanchor_macro_expr(body, span)),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::Seq {
            value: seq_value,
            body,
            ..
        } => crate::ast::Expr::Seq {
            occurrence: Default::default(),
            value: Box::new(reanchor_macro_expr(seq_value, span)),
            body: Box::new(reanchor_macro_expr(body, span)),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::Unit { .. } => crate::ast::Expr::Unit {
            source_trivia: Default::default(),
            occurrence: Default::default(),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::StrLit {
            value, annotation, ..
        } => crate::ast::Expr::StrLit {
            occurrence: Default::default(),
            value: value.clone(),
            annotation: annotation.clone(),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::IntLit {
            digits, annotation, ..
        } => crate::ast::Expr::IntLit {
            occurrence: Default::default(),
            diagnostic: Default::default(),
            digits: digits.clone(),
            annotation: annotation.clone(),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::FloatLit {
            digits, annotation, ..
        } => crate::ast::Expr::FloatLit {
            occurrence: Default::default(),
            digits: digits.clone(),
            annotation: annotation.clone(),
            meta: crate::ast::Meta::new(node_span),
        },
        crate::ast::Expr::BoolLit {
            value, annotation, ..
        } => crate::ast::Expr::BoolLit {
            occurrence: Default::default(),
            value: *value,
            annotation: annotation.clone(),
            meta: crate::ast::Meta::new(node_span),
        },
        other => other.clone(),
    }
}

pub(crate) fn macro_template_span_at_call(template_span: Span, call_span: Span) -> Span {
    Span::new(
        call_span.start,
        call_span.end.saturating_add(template_span.end),
    )
}

fn reanchor_macro_call_arg<P>(arg: &crate::ast::CallArg<P>, span: Span) -> crate::ast::CallArg<P>
where
    P: crate::ast::Phase<ExprResolved = (), ParamPatternExt = (), FnExprCapabilities = ()> + Clone,
{
    match arg {
        crate::ast::CallArg::Type(ty) => crate::ast::CallArg::Type(ty.clone()),
        crate::ast::CallArg::Value(expr) => {
            crate::ast::CallArg::Value(reanchor_macro_expr(expr, span))
        }
    }
}

fn reanchor_macro_signature<P>(
    sig: &crate::ast::Signature<P>,
    span: Span,
) -> crate::ast::Signature<P>
where
    P: crate::ast::Phase<ExprResolved = (), ParamPatternExt = (), FnExprCapabilities = ()> + Clone,
{
    crate::ast::Signature::from_parts(
        sig.params
            .iter()
            .map(|param| match param {
                crate::ast::SignatureParam::Type(tp) => {
                    crate::ast::SignatureParam::Type(tp.clone())
                }
                crate::ast::SignatureParam::Value(vp) => {
                    crate::ast::SignatureParam::Value(crate::ast::Param {
                        name: vp.name.clone(),
                        ty: vp.ty.clone(),
                        pattern: (),
                        meta: crate::ast::Meta::new(span),
                    })
                }
            })
            .collect(),
        sig.groups.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_reanchoring_preserves_explicit_empty_value_group() {
        let template = Expr::FnExpr {
            occurrence: Default::default(),
            sig: crate::ast::Signature::from_groups(vec![crate::ast::SignatureGroup::Value(
                Vec::new(),
            )]),
            ret_ty: None,
            body: Box::new(Expr::Unit {
                source_trivia: Default::default(),
                occurrence: Default::default(),
                meta: crate::ast::Meta::new(Span::new(0, 0)),
            }),
            meta: crate::ast::Meta::new(Span::new(0, 0)),
            caps: (),
        };

        let instantiated = reanchor_macro_template(&template, Span::new(42, 50));
        let Expr::FnExpr { sig, .. } = instantiated else {
            panic!("function template must instantiate to a function expression");
        };

        assert!(sig.params.is_empty());
        assert_eq!(
            sig.groups,
            vec![crate::ast::SignatureGroupKind::Value { len: 0 }]
        );
    }
}
