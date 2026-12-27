//! Tie the production continuation to the two-handler model.
use super::{Expect, LIB, Subject, body, edits};
use crate::{Result, between, compact, once, split};

fn project(template: &str, source: &str) -> Result<String> {
    let start = "pub(super) enum Finish";
    let decls = format!(
        "{start}{}",
        between(source, start, "pub(super) fn prepare")?
    )
    .replace("pub(super) ", "")
    .replace("#[cfg(feature = \"surface\")]", "")
    .replace("EvalRef<CheckedTerm>", "usize")
    .replace("String", "usize");
    let decls = edits(
        &decls,
        &[
            (
                "Box<crate::pass::typecheck_core::apply::fills::ProjectedEitherPrepared>",
                "usize",
            ),
            ("Done(Option<Value>)", "Done(Option<Built>)"),
        ],
    )?;
    // Leave the results of type tests unconstrained. Retain the order of
    // the arguments to every constructor.
    let block = body(source, "resume", "    ")?.replace("#[cfg(feature = \"surface\")]", "");
    let resume = edits(
        &block,
        &[
            (
                "finish_boolean(source, body, ctx)",
                "Some(Built::Boolean(body))",
            ),
            (
                "if let Some(checked) = as_checked_term_ref(&body) {",
                "if facts.checked {",
            ),
            ("is_projected_branch(source, &body)", "facts.projected"),
            (
                "checked_reflected_type_equiv(checked, &result_ty, source.builtin, ctx)",
                "facts.agrees",
            ),
            ("fresh_checked_term_value_name(\"right\")", "facts.name"),
            (
                "reflected_local_value(right_name.clone(), right_ty.clone())",
                "facts.payload",
            ),
            (
                "source.code.is_some() && as_checked_term_ref(&body).is_none()",
                "facts.compiled && !facts.checked",
            ),
            (
                "unreachable!(\"projected branch callback stages alternate\")",
                "assert(false); Step::Done(None)",
            ),
        ],
    )?;
    let resume = edits(
        &compact(&resume),
        &[
            (
                "finish_either( source, (left_ty, left_name, left_body), (right_ty, right_name.expect(\"prepared right binder\"), body), result_ty, value, ctx, )",
                "Some(Built::Either(left_ty, right_ty, result_ty, value, left_name, left_body, right_name.unwrap(), body))",
            ),
            (
                "finish_conditional( source, direct_type, projected, left, body, ctx, )",
                "Some(Built::Conditional(direct_type, projected, left, body))",
            ),
            (
                "source.proof().and_then(|proof| { crate::pass::typecheck_core::apply::fills::projected_intrinsic_either_finish( proof, *prepared, &left, &body, ) .ok() .map(projected_value) })",
                "Some(Built::Projected(prepared, left, body))",
            ),
        ],
    )?;
    edits(
        template,
        &[("FINISH", &decls), ("RESUME", &resume.replace("} ", "}\n"))],
    )
}

fn check_frames(engine: &str) -> Result {
    let arm = compact(between(
        engine,
        "Some(Frame::ReflectedBranch) => {",
        "Some(Frame::BinderCallback)",
    )?);
    for clause in [
        "self.push_frame(",
        "self.task(",
        "match callback.finish.resume(&callback.source, body, self.ctx)",
        "let handler = callback.source.handler(1);",
        "source: callback.source, finish, }); self.push_frame(Frame::ReflectedBranch);",
        "self.task(Task::Handler { handler, args })",
        "branch_callback::Step::Done(value) => { self.finish_callback(callback.source, value, &mut result)",
    ] {
        split(&arm, clause)?;
    }
    let engine = compact(engine);
    for clause in [
        "branch_callback::prepare(&source, self.ctx) { let handler = source.handler(0);",
        "if let Some(right) = right { self.push_frame(Frame::DirectResidual { builtin, base, right: None, }); Control::Eval(right)",
        "self.push_frame(Frame::ProofRetry { builtin: *builtin, base, });",
        "let args = self.values.take_args(base).into_vec(); self.reflect(builtin, args, false, &mut result)",
    ] {
        split(&engine, clause)?;
    }
    Ok(())
}

pub(super) fn verify(subject: &Subject, execution: &str) -> Result {
    check_frames(execution)?;
    let source = subject.source("normalization/execution/branch_callback.rs")?;
    let template = subject.template("branches.rs.in")?;
    subject.verify(
        "branch",
        &project(&template, &source)?,
        LIB,
        Expect::Verified(1),
    )?;
    let (prefix, resume) = split(&source, "impl Finish {")?;
    for (name, old, new) in [
        ("repeat_left", "left_body: Some(body),", "left_body: None,"),
        (
            "unbound_right",
            "right_name: Some(right_name),",
            "right_name: None,",
        ),
        ("wrong_payload", "Some(payload),", "Some(right_name),"),
        (
            "ignore_type",
            "if !checked_reflected_type_equiv(checked,",
            "if false && !checked_reflected_type_equiv(checked,",
        ),
        (
            "ignore_projected",
            "else if !is_projected_branch(source, &body)",
            "else if false && !is_projected_branch(source, &body)",
        ),
        (
            "repeat_projected",
            r#"right: None,
                    left: Some(body),"#,
            r#"right: Some(right),
                    left: None,"#,
        ),
        (
            "lose_projected",
            r#"Some(right),
            ),"#,
            r#"Some(body),
            ),"#,
        ),
        (
            "drop_compiled",
            "if source.code.is_some() && as_checked_term_ref(&body).is_none()",
            "if false && source.code.is_some() && as_checked_term_ref(&body).is_none()",
        ),
    ] {
        let changed = format!("{prefix}impl Finish {{{}", once(resume, old, new)?);
        subject.verify(
            name,
            &project(&template, &changed)?,
            LIB,
            Expect::InRoutine("fn resume", &["postcondition not satisfied"]),
        )?;
    }
    Ok(())
}
