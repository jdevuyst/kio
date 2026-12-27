//! Prove staging, slot lookup and tail capture from the actual recovery code.
mod extract;
mod staging;
use super::{Expect, LIB, Subject};
use crate::{Result, between, compact, fingerprint, once, split};
use std::fmt::Write;

pub(super) fn check(subject: &Subject) -> Result {
    let source = subject.source("pass/structural_recovery.rs")?;
    let ast = subject.source("ast.rs")?;
    let hashes = digests(&source, &ast)?;
    if hashes != subject.template("reviewed-source.sha256")? {
        return Err(format!("review structural recovery and its proof correspondence before updating reviewed-source.sha256\n{hashes}").into());
    }
    staging::check(subject, &source)?;
    slots(
        subject,
        &ast,
        "Sum",
        "right_spine_sum_slot_for_arity",
        "P",
        "    ",
    )?;
    slots(
        subject,
        &subject.source("backends/reconstruct.rs")?,
        "Product",
        "nth_product_slot_ty_for_arity",
        "Routed",
        "",
    )?;
    let template = subject.template("guard.rs")?;
    let flags = &["--edition", "2024", "--triggers-mode", "silent"];
    subject.verify(
        "actual",
        &extract::guard(&source, &template)?,
        flags,
        Expect::Verified(24),
    )?;
    for (name, old, new, signature) in [
        (
            "no-capture-guard",
            "            && !self.either_tail_is_captured(fr)\n",
            "",
            "fn can_flatten",
        ),
        (
            "ignore-path",
            "                    self.captures.insert(*key, true);",
            "                    self.captures.insert(*key, false);",
            "fn visit_path",
        ),
        (
            "skip-right-handler",
            "                    self.visit(right);",
            "",
            "fn visit_candidate",
        ),
        (
            "mask-before-initializer",
            "                self.visit(value);\n                let shadowed = self.active.remove_entry(name.as_str());",
            "                let shadowed = self.active.remove_entry(name.as_str());\n                self.visit(value);",
            "fn visit_let",
        ),
        (
            "skip-function-mask",
            "                    self.visit(body);\n                    self.active.extend(shadowed);",
            "                    self.active.extend(shadowed);\n                    self.visit(body);",
            "fn visit_function",
        ),
        (
            "negate-memo-hit",
            "            return captured;",
            "            return !captured;",
            "fn either_tail_is_captured",
        ),
        (
            "poison-next-query",
            "            return captured;",
            "            self.either_tail_captures.insert(key, !captured);\n            return captured;",
            "fn either_tail_is_captured",
        ),
        (
            "negate-memo-miss",
            "        self.either_tail_captures[&key]\n",
            "        !self.either_tail_captures[&key]\n",
            "fn either_tail_is_captured",
        ),
        (
            "staged-wrong-callee",
            "                    callee: Box::new(enriched_local_path(binding, span)),\n                    args: vec![CallArg::Value(enriched_local_path(&param, span))],",
            "                    callee: Box::new(enriched_local_path(&param, span)),\n                    args: vec![CallArg::Value(enriched_local_path(&param, span))],",
            "fn build_arm",
        ),
        (
            "early-arm-pop",
            "            self.locals.push(param.to_owned());\n            let body = self.recover_expr(body);\n            self.locals.pop();",
            "            self.locals.push(param.to_owned());\n            self.locals.pop();\n            let body = self.recover_expr(body);",
            "fn build_arm",
        ),
        (
            "unrestored-arm-scope",
            "            let body = self.recover_expr(body);\n            self.locals.pop();",
            "            let body = self.recover_expr(body);",
            "fn build_arm",
        ),
        (
            "wrong-unit-test",
            "        } else if matches!(payload_ty, Type::Unit { .. })",
            "        } else if matches!(payload_ty, Type::Sum { .. })",
            "fn build_arm",
        ),
        (
            "recover-handler-twice",
            "            let callee = self.recover_expr(handler);",
            "            self.recover_expr(handler);\n            let callee = self.recover_expr(handler);",
            "fn build_arm",
        ),
        (
            "swap-handler-slots",
            "    Some((value_arg(values, 1)?, value_arg(values, 2)?))",
            "    Some((value_arg(values, 2)?, value_arg(values, 1)?))",
            "fn either_handler_args",
        ),
        (
            "swap-immediate-forwarding",
            "        .then_some((param, left, right))",
            "        .then_some((param, right, left))",
            "fn immediate_either_continuation",
        ),
        (
            "swap-inner-handlers",
            "                (inner_fl, None),\n                (inner_fr, None),",
            "                (inner_fr, None),\n                (inner_fl, None),",
            "fn collect_either_arms<'ty>",
        ),
        (
            "peel-terminal-right-payload",
            "            let right = self.arm_from_handler(fr, fr_binding, right_ty);",
            "            let right = self.arm_from_handler(fr, fr_binding, left_ty);",
            "fn collect_either_arms<'ty>",
        ),
    ] {
        let proof = extract::guard(&once(&source, old, new)?, &template)?;
        subject.verify(
            name,
            &proof,
            flags,
            Expect::InRoutine(
                signature,
                &["postcondition not satisfied", "assertion failed"],
            ),
        )?;
    }
    Ok(())
}

// Include the branches whose recursion and projections are reviewed manually.
fn digests(source: &str, ast: &str) -> Result<String> {
    let mut out = String::new();
    for (code, spans) in [
        (
            source,
            &[
                (
                    "empty memo initialization",
                    "struct Recoverer<'a> {",
                    "    fn fresh_name(",
                ),
                (
                    "function lifetime",
                    "    fn recover_fn_def(",
                    "    fn recover_package_file(",
                ),
                (
                    "handler classification",
                    "fn handler_is_immediate_value(",
                    "fn expr_is_immediate_value(",
                ),
                (
                    "dispatch recovery",
                    "    fn recover_either(",
                    "    // ---- pattern: conditional",
                ),
                ("argument packet", "fn call_callee(", "fn as_unary_fn("),
                (
                    "candidate and walk",
                    "fn as_unary_fn(",
                    "/// The number of slots in a product type",
                ),
            ][..],
        ),
        (
            ast,
            &[
                (
                    "Prime inhabitants",
                    "impl Phase for Prime {",
                    "/// Post-`Prime` structural IR",
                ),
                (
                    "path spelling",
                    "impl PathSegment {",
                    "// ---- Phase markers",
                ),
                (
                    "value parameter projection",
                    "    pub fn value_params(",
                    "    pub fn value_param_count(",
                ),
            ][..],
        ),
    ] {
        for &(label, opener, closer) in spans {
            let chunk = between(code, opener, closer)?;
            writeln!(out, "{}  {label}", fingerprint(&format!("{opener}{chunk}")))?;
        }
    }
    Ok(out)
}

fn slots(
    subject: &Subject,
    source: &str,
    node: &str,
    name: &str,
    phase: &str,
    indent: &str,
) -> Result {
    let start = format!("{indent}pub fn {name}(");
    let function = between(source, &start, &format!("\n{indent}}}\n"))?;
    let (args, body) = split(function, &format!(") -> Option<&Type<{phase}>> {{\n"))?;
    if compact(args) != format!("t: &Type<{phase}>, index: usize, arity: usize,") {
        return Err(format!("review {node} slot signature").into());
    }
    // Expose the number of right links left to the loop invariant.
    let body = once(
        body,
        "for _ in 0..index {",
        r"for k in 0..index
            invariant
                index < arity,
                slot(t, index as int, arity as int) == slot(cur, index - k, arity - k),
        {",
    )?;
    let template = subject.template("slots.rs.in")?.replace("NODE", node);
    let proof = |body: &str| once(&template, "BODY", body);
    subject.verify("slots", &proof(&body)?, LIB, Expect::Verified(3))?;
    for (name, old, new, failure) in [
        (
            "past_end",
            "index >= arity",
            "index > arity",
            "invariant not satisfied",
        ),
        (
            "stay_at_root",
            "cur = right",
            "cur = t",
            "invariant not satisfied",
        ),
        (
            "drop_last",
            "Some(cur)",
            "None",
            "postcondition not satisfied",
        ),
        (
            "take_whole",
            "Some(left)",
            "Some(cur)",
            "postcondition not satisfied",
        ),
    ] {
        subject.verify(
            name,
            &proof(&once(&body, old, new)?)?,
            LIB,
            Expect::Rejected(&[failure]),
        )?;
    }
    Ok(())
}
