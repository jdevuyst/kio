//! Verify the index updates and replay contract of the deferred macro batch.
use super::{Expect, Subject};
use crate::{Result, once, split};

fn section<'a>(source: &'a str, start: &str, end: &str) -> Result<&'a str> {
    let (_, rest) = split(source, start)?;
    let (body, _) = split(rest, end)?;
    Ok(body)
}

fn loop_body(source: &str) -> Result<&str> {
    let function = section(
        source,
        "    fn discharge_user_macro_batch(",
        "        if let Some(replay_loop_start)",
    )?;
    // Check both computation paths, the validation slot for every input,
    // and the point at which an error becomes visible during replay.
    let compact = function.split_whitespace().collect::<Vec<_>>().join(" ");
    for snippet in [
        "let mut unique_by_key = HashMap::new(); let mut unique = Vec::new(); let mut obligation_unique_indices = Vec::with_capacity(obligations.len());",
        "let compute = |(ob_index, key): &(usize, Option<UserMacroMemoKey>)| { Some(compute_user_macro_deferred_template( &obligations[*ob_index], key.clone(), env, elaborations, memo, )) };",
        "let mut computed: Vec<_> = if execution.parallelizes(unique.len()) { crate::maybe_par_iter!(&unique).map(compute).collect() } else { unique.iter().map(compute).collect() };",
        r#"let validations: Vec<_> = obligations .iter() .zip(&obligation_unique_indices) .map(|(ob, unique_index)| match unique_index { Some(index) => match computed[*index] .as_ref() .expect("unique macro template result missing") { Ok(Ok(template)) => Some(validate_user_macro_template_result( template, ob, env, elaborations, )), _ => None, }, None => None, }) .collect();"#,
        "for ((ob, unique_index), validation) in obligations .into_iter() .zip(obligation_unique_indices) .zip(validations) { let template = match (ob.precomputed_template.as_ref(), unique_index)",
        "(None, Some(unique_index)) => match computed[unique_index] .as_ref()",
        r#"Err(_) => { return Err(computed[unique_index] .take() .expect("unique macro template result missing") .expect_err("checked error arm above")); }"#,
        "if let Some(validation) = validation { validation?; } let elaborated = user_macro_template_to_elaboration(",
    ] {
        split(&compact, snippet)?;
    }
    Ok(section(
        function,
        "        for (ob_index, ob) in obligations.iter().enumerate() {\n",
        "        }\n        if let Some(key_start)",
    )?
    .trim())
}

fn project(body: &str, template: &str) -> Result<String> {
    // The prefix proof sees one obligation. Retain the entry for an early
    // continue and put the remaining key and index updates in its else arm.
    let body = once(body, "ob.precomputed_template.is_some()", "ob.precomputed")?;
    let body = once(&body, "continue;\n            }", "} else {")? + "\n}";
    let body = once(&body, "user_macro_template_memo_key(ob, env)", "ob.key")?;
    let body = once(
        &body,
        "unique_by_key.get_key_value(&key)",
        "get(unique_by_key, key)",
    )?;
    let body = once(&body, "Some((stored, &index))", "Some((stored, index))")?;
    let body = once(
        &body,
        "unique_by_key.insert(key.clone(), index);",
        "unique_by_key = insert(unique_by_key, key, index);",
    )?;
    let body = body
        .replace("key.reuse_matches(stored)", "guard(key, stored)")
        .replace(
            "let index = unique.len();",
            "let index = unique.len() as int;",
        )
        .replace("unique.push(", "unique = unique.push(")
        .replace(
            "obligation_unique_indices.push(",
            "obligation_unique_indices = obligation_unique_indices.push(",
        );
    once(template, "INSERT_PRODUCTION_STEP", &body)
}

pub(super) fn check(subject: &Subject) -> Result {
    let source = subject.source("pass/typecheck_full.rs")?;
    let body = loop_body(&source)?;
    for (operation, altered) in [
        ("execution.parallelizes(unique.len())", "true"),
        (
            "crate::maybe_par_iter!(&unique).map(compute)",
            "crate::maybe_par_iter!(&unique).rev().map(compute)",
        ),
        (
            "unique.iter().map(compute)",
            "unique.iter().skip(1).map(compute)",
        ),
    ] {
        if loop_body(&once(&source, operation, altered)?).is_ok() {
            return Err(format!("accepted an altered macro dispatch: {altered}").into());
        }
    }
    let template = subject.template("plan.rs")?;
    let flags = &["--triggers-mode", "silent"];
    subject.verify(
        "production",
        &project(body, &template)?,
        flags,
        Expect::Verified(4),
    )?;
    let assertion = "error: assertion failed";
    let postcondition = "error: postcondition not satisfied";
    for (name, old, new, failure) in [
        (
            "omit_guard",
            "if key.reuse_matches(stored)",
            "if true",
            assertion,
        ),
        ("stale_index", "=> index,", "=> 0,", assertion),
        (
            "replace_representative",
            "if existing.is_none()",
            "if true",
            postcondition,
        ),
        (
            "drop_precomputed",
            "obligation_unique_indices.push(None);",
            "",
            postcondition,
        ),
    ] {
        let mutant = once(body, old, new)?;
        subject.verify(
            name,
            &project(&mutant, &template)?,
            flags,
            Expect::Rejected(&[failure]),
        )?;
    }
    Ok(())
}
