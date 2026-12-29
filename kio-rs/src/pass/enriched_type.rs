//! Type comparisons shared by structural recovery and optimization.
use crate::ast::{Enriched, Type};

/// Compare types written in the same scope, ignoring source locations.
/// Retain binder names and kinds even if the body never mentions them.
/// An optimizer may miss a rewrite when aliases differ, but must never
/// substitute a value with a different type.
pub(super) fn structural_type_equal(a: &Type<Enriched>, b: &Type<Enriched>) -> bool {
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
            a_segments.len() == b_segments.len()
                && a_segments
                    .iter()
                    .zip(b_segments)
                    .all(|(a, b)| a.name == b.name)
                && a_args.len() == b_args.len()
                && a_args
                    .iter()
                    .zip(b_args)
                    .all(|(a, b)| structural_type_equal(a, b))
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
        ) => structural_type_equal(a_param, b_param) && structural_type_equal(a_ret, b_ret),
        (
            Type::Product {
                left: a_left,
                right: a_right,
                ..
            },
            Type::Product {
                left: b_left,
                right: b_right,
                ..
            },
        )
        | (
            Type::Sum {
                left: a_left,
                right: a_right,
                ..
            },
            Type::Sum {
                left: b_left,
                right: b_right,
                ..
            },
        ) => structural_type_equal(a_left, b_left) && structural_type_equal(a_right, b_right),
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
                && a_param.effective_kind() == b_param.effective_kind()
                && structural_type_equal(a_body, b_body)
        }
        _ => false,
    }
}
