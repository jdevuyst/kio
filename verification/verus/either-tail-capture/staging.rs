//! Recover branch arguments and the staging order from the production code.
use super::{Expect, LIB, Subject};
use crate::{Result, between, compact, once, split, unique};
use std::fmt::Write;

fn body<'a>(source: &'a str, name: &str) -> Result<&'a str> {
    let tag = format!("    fn {name}(");
    let code = between(source, &tag, "\n    }")?;
    Ok(code.split_once("{\n").ok_or("missing function body")?.1)
}

fn operands(source: &str, group: &str, count: usize) -> Result<String> {
    let pattern = format!(
        r"let (\w+) = value_arg\({}, (\d+)\)\?;",
        fancy_regex::escape(group)
    );
    let mut text = String::new();
    for captures in fancy_regex::Regex::new(&pattern)?.captures_iter(source) {
        let found = captures?;
        writeln!(text, "        let {} = values[{}];", &found[1], &found[2])?;
    }
    if text.lines().count() != count {
        return Err(format!("expected {count} value operands of {group}").into());
    }
    Ok(text)
}

fn section<'a>(source: &'a str, first: &str, last: &str) -> Result<&'a str> {
    let (_, tail) = split(source, first)?;
    let (part, _) = split(tail, last)?;
    let start = source.len() - tail.len() - first.len();
    Ok(&source[start..start + first.len() + part.len()])
}

fn conditional(source: &str) -> Result<String> {
    let block = body(source, "recover_conditional")?;
    let slots = operands(block, "values", 3)?;
    let plan = section(
        block,
        "        let then_is_pure =",
        "        let recovered = Expr::EnrichedConditional",
    )?;
    let branches = unique(
        block,
        concat!(
            r"cond: Box::new\((\w+)\),\s*",
            r"then_branch: Box::new\(self\.recover_branch_thunk\((\w+), (\w+)\.as_deref\(\)\)\),\s*",
            r"else_branch: Box::new\(self\.recover_branch_thunk\((\w+), (\w+)\.as_deref\(\)\)\),"
        ),
    )?;
    Ok(format!(
        r"{slots}{plan}        Plan {{
            staged,
            subject: {},
            left: ({}.result, {}),
            right: ({}.result, {}),
        }}",
        &branches[1], &branches[2], &branches[3], &branches[4], &branches[5]
    ))
}

fn short(source: &str) -> Result<String> {
    let block = body(source, "recover_short_circuit")?;
    let plan = section(
        block,
        "        let mut staged =",
        "        let right = self.recover_branch_thunk",
    )?;
    let plan = once(plan, "matches!(left, Expr::Path { .. })", "left.path")?;
    let plan = once(
        &plan,
        "enriched_local_path(&name, left.span())",
        "enriched_local_path(&name)",
    )?;
    split(
        block,
        "let right = self.recover_branch_thunk(right, right_binding.as_deref());",
    )?;
    split(
        &compact(block),
        "Some(wrap_staged_values( staged, short_circuit_conditional(intrinsic, left, right, result_ty, e.span()), ))",
    )?;
    let choose = between(source, "fn short_circuit_conditional(", "\n}")?;
    let branches = fancy_regex::Regex::new(r#""__(and|or)__" => (\(.*?\)),\n"#)?
        .captures_iter(choose)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if branches.len() != 2 || &branches[0][1] != "and" || &branches[1][1] != "or" {
        return Err("review short-circuit polarity".into());
    }
    let uses = unique(
        choose,
        r"cond: Box::new\((\w+)\),\s*then_branch: Box::new\((\w+)\),\s*else_branch: Box::new\((\w+)\),",
    )?;
    let slots = operands(block, "call.value_part", 2)?;
    Ok(format!(
        r"{slots}{plan}        let right = match right_binding {{
            Some(name) => Use::Binding(name),
            None => self.recover_expr(right),
        }};
        let (then_branch, else_branch) = if and {{ {} }} else {{ {} }};
        Short {{ staged, test: {}, when_true: {}, when_false: {} }}",
        branches[0][2].replace("left.clone()", "left"),
        branches[1][2].replace("left.clone()", "left"),
        &uses[1],
        &uses[2],
        &uses[3]
    ))
}

fn check_thunk(source: &str) -> Result {
    let stripped = body(source, "recover_branch_thunk")?
        .lines()
        .map(str::trim)
        .filter(|line| {
            ![
                "source_trivia:",
                "occurrence:",
                "diagnostic:",
                "meta:",
                "ext:",
            ]
            .iter()
            .any(|key| line.starts_with(key))
        })
        .collect::<Vec<_>>()
        .join(" ");
    if stripped
        != concat!(
            "if let Some(binding) = binding { let span = thunk.span(); ",
            "return Expr::Call { callee: Box::new(enriched_local_path(binding, span)), ",
            "args: Vec::new(), }; } if let Some(body) = as_nullary_fn(thunk) { ",
            "return self.recover_expr(body); } let span = thunk.span(); ",
            "Expr::Call { callee: Box::new(self.recover_expr(thunk)), args: Vec::new(), }"
        )
    {
        return Err("review branch invocation against the recovered binding".into());
    }
    let literal = between(source, "fn as_nullary_fn(", "\n}")?;
    if compact(literal.split_once("{\n").ok_or("missing literal thunk")?.1)
        != "match e { Expr::FnExpr { sig, body, .. } if sig.groups.len() == 1 && sig.params.is_empty() => { Some(body) } _ => None, }"
    {
        return Err("review the literal thunk projection".into());
    }
    Ok(())
}

fn extract(template: &str, source: &str) -> Result<String> {
    check_thunk(source)?;
    let stage = once(
        body(source, "stage_call_value")?,
        "self.fresh_name()",
        "value.fresh",
    )?;
    let stage = once(&stage, "name: name.clone(),", "name,")?;
    let stage = once(&stage, "            span: value.span(),\n", "")?;
    let subject = once(
        body(source, "recover_or_stage_call_value")?,
        "&name, value.span()",
        "&name",
    )?;
    let block = body(source, "recover_either")?;
    let slots = operands(block, "values", 3)?;
    let bindings = section(
        block,
        "        let left_is_pure =",
        "        let mut arms =",
    )?;
    let arms = unique(
        block,
        r"self\.collect_either_arms\(\s*\((\w+), (\w+)\.as_deref\(\)\),\s*\((\w+), (\w+)\.as_deref\(\)\),",
    )?;
    let test = unique(block, r"scrutinee: Box::new\((\w+)\)")?;
    let plan = format!(
        r"{slots}{bindings}        Plan {{
            staged,
            subject: {},
            left: ({}.result, {}),
            right: ({}.result, {}),
        }}",
        &test[1], &arms[1], &arms[2], &arms[3], &arms[4]
    );
    let mut proof = template.to_owned();
    for (key, value) in [
        ("COND", conditional(source)?),
        ("SHORT", short(source)?),
        ("STAGE", stage),
        ("SUBJECT", subject),
        ("PLAN", plan),
    ] {
        proof = once(&proof, key, &value)?;
    }
    Ok(proof)
}

pub(super) fn check(subject: &Subject, source: &str) -> Result {
    let wrapper = compact(between(source, "fn wrap_staged_values(", "\n}")?);
    for seam in [
        ".into_iter() .rev() .fold(body, |body, staged| Expr::Let {",
        "name: staged.name,",
        "value: Box::new(staged.value),",
        "body: Box::new(body),",
    ] {
        split(&wrapper, seam)?;
    }
    for method in ["recover_either", "recover_conditional"] {
        split(
            body(source, method)?,
            "Some(wrap_staged_values(staged, recovered))",
        )?;
    }
    let template = subject.template("staging.rs.in")?;
    subject.verify(
        "staging_original",
        &extract(&template, source)?,
        LIB,
        Expect::Verified(12),
    )?;
    let reject = |name: &str, code: &str, routine: &str| {
        subject.verify(
            &format!("staging_{name}"),
            &extract(&template, code)?,
            LIB,
            Expect::InRoutine(&format!("fn {routine}"), &["postcondition not satisfied"]),
        )
    };
    let block = body(source, "recover_either")?;
    let left = section(
        block,
        "        let fl_binding =",
        "        let fr_binding =",
    )?;
    let right = section(block, "        let fr_binding =", "        let mut arms =")?;
    reject(
        "reversed_factories",
        &once(source, &format!("{left}{right}"), &format!("{right}{left}"))?,
        "plan",
    )?;
    for (name, old, new, routine) in [
        (
            "skip_subject",
            "!left_is_pure || !right_is_pure",
            "!left_is_pure && !right_is_pure",
            "plan",
        ),
        (
            "wrong_slot",
            "let fl = value_arg(values, 1)?",
            "let fl = value_arg(values, 2)?",
            "plan",
        ),
        (
            "swap_purity",
            "right_is_pure = self.evaluation_is_pure(fr)",
            "right_is_pure = self.evaluation_is_pure(fl)",
            "plan",
        ),
        (
            "skip_factory",
            "if !left_is_pure {",
            "if left_is_pure {",
            "plan",
        ),
        (
            "wrong_factory",
            "self.stage_call_value(fr,",
            "self.stage_call_value(fl,",
            "plan",
        ),
        (
            "wrong_arm",
            "(fr, fr_binding.as_deref())",
            "(fr, fl_binding.as_deref())",
            "plan",
        ),
        (
            "reverse_immediate",
            "if expr_is_immediate_value(value) {",
            "if !expr_is_immediate_value(value) {",
            "recover_or_stage_call_value",
        ),
        (
            "wrong_use",
            "enriched_local_path(&name, value.span())",
            "enriched_local_path(&name, value.span()); self.recover_expr(value)",
            "recover_or_stage_call_value",
        ),
        (
            "if_wrong_test",
            "let cond = value_arg(values, 0)?",
            "let cond = value_arg(values, 1)?",
            "conditional",
        ),
        (
            "if_ignore_else",
            "!then_is_pure || !else_is_pure",
            "!then_is_pure",
            "conditional",
        ),
        (
            "if_wrong_thunk",
            "self.stage_call_value(else_thunk,",
            "self.stage_call_value(then_thunk,",
            "conditional",
        ),
        (
            "if_wrong_use",
            "else_thunk, else_binding.as_deref()",
            "else_thunk, then_binding.as_deref()",
            "conditional",
        ),
    ] {
        let method = match routine {
            "plan" => "recover_either",
            "conditional" => "recover_conditional",
            _ => routine,
        };
        let block = body(source, method)?;
        reject(
            name,
            &once(source, block, &once(block, old, new)?)?,
            routine,
        )?;
    }
    for (name, old, new) in [
        (
            "and_wrong_arm",
            "\"__and__\" => (right, left.clone()),",
            "\"__and__\" => (left.clone(), right),",
        ),
        (
            "or_loses_left",
            "\"__or__\" => (left.clone(), right),",
            "\"__or__\" => (right, right),",
        ),
        (
            "logic_wrong_value",
            "let left = value_arg(call.value_part, 0)?",
            "let left = value_arg(call.value_part, 1)?",
        ),
        (
            "logic_no_factory",
            "let right_binding = if self.evaluation_is_pure(right)",
            "let right_binding = if !self.evaluation_is_pure(right)",
        ),
        (
            "logic_stage_right_twice",
            "let name = self.stage_call_value(left, &mut staged);",
            "let name = self.stage_call_value(right, &mut staged);",
        ),
    ] {
        reject(name, &once(source, old, new)?, "short")?;
    }
    Ok(())
}
