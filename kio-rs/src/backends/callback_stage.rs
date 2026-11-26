//! Exact first-class callback occurrences, independent of host carrier choice.

use super::value_plan::{ValuePlan, ValueUse, ValueUseId};

/// Visit callback stages below the supplied value roots in semantic order.
/// A selected source alias owns its entire occurrence. Outer contexts stop at
/// that boundary, even when its underlying stage shares another carrier.
pub(crate) fn walk(
    values: &ValuePlan,
    roots: impl IntoIterator<Item = (ValueUseId, String, String)>,
    named: impl Fn(ValueUseId) -> bool,
    mut select: impl FnMut(ValueUseId, String, String),
) {
    let mut pending = roots.into_iter().collect::<Vec<_>>();
    pending.reverse();
    while let Some((id, path, preferred)) = pending.pop() {
        if named(id) {
            continue;
        }
        let mut child = |id, step: &str| {
            pending.push((id, format!("{path}.{step}"), format!("{preferred}{step}")));
        };
        match values.use_at(id) {
            ValueUse::Forall { result, .. } => {
                child(*result, "Next");
                select(id, path, preferred);
            }
            ValueUse::Product { left, right } | ValueUse::Sum { left, right } => {
                child(*right, "Right");
                child(*left, "Left");
            }
            ValueUse::Apply { args, .. } => {
                for (index, &arg) in args.iter().enumerate().rev() {
                    child(arg, &format!("TypeArgument{}", index + 1));
                }
            }
            ValueUse::Function { domain, result, .. } => {
                child(*result, "Result");
                child(*domain, "Argument");
            }
            _ => {}
        }
    }
}
