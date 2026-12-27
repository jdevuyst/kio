//! Verify the evaluator's worklists and the bounds at recursive callbacks.
mod branches;
mod model;
use super::{Expect, LIB, Subject};
use crate::{Result, edits, once, split};

fn body<'a>(source: &'a str, name: &str, indent: &str) -> Result<&'a str> {
    let (_, tail) = split(source, &format!("fn {name}("))?;
    let (_, block) = tail
        .split_once("{\n")
        .ok_or_else(|| format!("missing body of {name}"))?;
    Ok(block
        .split_once(&format!("\n{indent}}}"))
        .ok_or_else(|| format!("missing end of {name}"))?
        .0)
}

pub(super) fn check(subject: &Subject) -> Result {
    let execution = subject.source("normalization/execution.rs")?;
    let budget = subject.template("budget.rs.in")?;
    let proof = model::fuel(subject, &budget, &execution)?;
    let views = model::reflected(subject, &budget)?;
    branches::verify(subject, &execution)?;
    let flags = &[
        "--edition",
        "2024",
        "--crate-type=lib",
        "--cfg",
        "feature=\"surface\"",
    ];
    subject.verify("original", &proof, flags, Expect::Verified(32))?;
    for (name, old, new, failure) in [
        (
            "no_arity_consumption",
            "variable.arity.saturating_sub(args.len())",
            "variable.arity",
            "postcondition not satisfied",
        ),
        (
            "local_qualified_head",
            "if segments.len() == 1 {",
            "if segments.len() >= 1 {",
            "postcondition not satisfied",
        ),
        (
            "zero_canonical_arity",
            r#"    canonical
}"#,
            r#"    0
}"#,
            "postcondition not satisfied",
        ),
        (
            "entry_slot",
            "current_measure: measure,",
            "current_measure: 0,",
            "postcondition not satisfied",
        ),
        (
            "restore_parent",
            "current_measure: next,",
            "current_measure,",
            "postcondition not satisfied",
        ),
        (
            "replace_root",
            r#"root_measure,
                    current_measure: next,"#,
            r#"root_measure: current_measure,
                    current_measure: next,"#,
            "postcondition not satisfied",
        ),
        (
            "wrong_step",
            "step: step.clone(),",
            "step: 0,",
            "postcondition not satisfied",
        ),
        (
            "exchange_operands",
            r#"args: (recur, fuel, input),
                });"#,
            r#"args: (recur, input, fuel),
                });"#,
            "postcondition not satisfied",
        ),
        (
            "weak_root",
            "*next < root_measure",
            "*next <= root_measure",
            "postcondition not satisfied",
        ),
        (
            "weak_current",
            "*next < current_measure",
            "*next <= current_measure",
            "postcondition not satisfied",
        ),
        (
            "lost_contribution",
            "total.checked_add(measure)?",
            "total",
            "invariant not satisfied",
        ),
        (
            "missing_successor",
            "arity.checked_add(1)?",
            "*arity",
            "invariant not satisfied",
        ),
        (
            "skip_fields",
            "extend(&mut pending, data.args(), mode);",
            "",
            "invariant not satisfied",
        ),
        (
            "open_handle",
            "Value::ReflType(_) if nested_in_data => 1,",
            "",
            "postcondition not satisfied",
        ),
        (
            "partial_edge",
            "projected.structural_measure()?",
            "projected.initial_structural_measure()?",
            "postcondition not satisfied",
        ),
        (
            "skip_arguments",
            "extend_types(&mut pending, args, unresolved_children_are_zero)",
            "()",
            "invariant not satisfied",
        ),
        (
            "count_hole",
            "if unresolved_children_are_zero {",
            "if false {",
            "postcondition not satisfied",
        ),
    ] {
        subject.verify(
            name,
            &once(&proof, old, new)?,
            flags,
            Expect::Rejected(&[failure]),
        )?;
    }
    // The nested loop has both progress and exit obligations.
    let alias = [&["--rlimit", "120"][..], flags].concat();
    subject.verify("alias_walk", &views, &alias, Expect::Verified(9))?;
    for (name, old, new, failure) in [
        (
            "discard_redirect",
            "continue;",
            "break;",
            "invariant not satisfied",
        ),
        (
            "ignore_binder",
            "!segments.bound",
            "true",
            "postcondition not satisfied",
        ),
        (
            "accept_neutral_edge",
            "if !initial {",
            "if false {",
            "invariant not satisfied",
        ),
        (
            "drop_appended",
            "extend_views(&mut pending, appended, initial);",
            "",
            "invariant not satisfied",
        ),
    ] {
        let count = if name == "drop_appended" { 2 } else { 1 };
        if views.matches(old).count() != count {
            return Err(format!("review alias control {name}").into());
        }
        subject.verify(
            name,
            &views.replace(old, new),
            &alias,
            Expect::Rejected(&[failure]),
        )?;
    }
    Ok(())
}
