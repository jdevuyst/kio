"""Verify the evaluator's reflected branch continuation on arbitrary operand identities."""
from pathlib import Path
import re
import subprocess
import sys


def exactly(source, before, after):
    if source.count(before) != 1:
        sys.exit(f"review branch continuation projection at {before!r}")
    return source.replace(before, after)


def project(source):
    declarations = source[source.index("pub(super) enum Finish"):source.index("pub(super) fn prepare")]
    declarations = declarations.replace("pub(super) ", "").replace('#[cfg(feature = "surface")]', "")
    declarations = declarations.replace("EvalRef<CheckedTerm>", "usize").replace("String", "usize")
    declarations = exactly(declarations, "Box<crate::pass::typecheck_core::apply::fills::ProjectedEitherPrepared>", "usize")
    declarations = exactly(declarations, "Done(Option<Value>)", "Done(Option<Built>)")
    resume = source.split("pub fn resume(")[1].split("{\n", 1)[1].split("\n    }", 1)[0]
    resume = resume.replace('#[cfg(feature = "surface")]', "")
    # Project type tests to arbitrary observations and construction to its
    # ordered operands. No test is assumed to succeed.
    for before, after in (
        ("finish_boolean(source, body, ctx)", "Some(Built::Boolean(body))"),
        ("let Some(body) = as_checked_term(&body) else {", "if !facts.checked {"),
        ("checked_reflected_type_equiv(&body, &result_ty, source.builtin, ctx)", "facts.agrees"),
        ('fresh_checked_term_value_name("right")', "facts.name"),
        ("reflected_local_value(right_name.clone(), right_ty.clone())", "facts.payload"),
        ("source.code.is_some() && as_checked_term_ref(&body).is_none()", "facts.compiled && !facts.checked"),
        ('unreachable!("projected branch callback stages alternate")', 'assert(false); Step::Done(None)'),
    ):
        resume = exactly(resume, before, after)
    compact = " ".join(resume.split())
    for before, after in (
        ('reflected_checked_value( ProjectedTermConstruction::Either { left_ty, right_ty, value, '
         'left_name, left_body, right_name: right_name.expect("prepared right binder"), '
         'right_body: body, }, result_ty, )',
         'Some(Built::Either(left_ty, right_ty, result_ty, value, left_name, left_body, right_name.unwrap(), body))'),
        ('finish_conditional( source, direct_type, projected, left, body, ctx, )',
         'Some(Built::Conditional(direct_type, projected, left, body))'),
        ('source.proof().and_then(|proof| { crate::pass::typecheck_core::apply::fills::'
         'projected_intrinsic_either_finish( proof, *prepared, &left, &body, ) .ok() .map(projected_value) })',
         'Some(Built::Projected(prepared, left, body))'),
    ):
        compact = exactly(compact, before, after)
    template = Path(__file__).with_name("branches.rs.in").read_text(encoding="utf-8")
    return template.replace("FINISH", declarations).replace("RESUME", compact.replace("} ", "}\n"))


def check_frames(engine):
    # Only this transition returns to ReflectedBranch. The right-hand
    # handler comes from the saved source, including after a nested call.
    arm = engine.split("Some(Frame::ReflectedBranch) => {")[1].split("Some(Frame::BinderCallback)")[0]
    if arm.count("self.push_frame(") != 1 or arm.count("self.task(") != 1:
        sys.exit("review the number of branch resumptions")
    for clause in (
        "match callback.finish.resume(&callback.source, body, self.ctx)",
        "let handler = callback.source.handler(1);",
        "source: callback.source, finish, }); self.push_frame(Frame::ReflectedBranch);",
        "self.task(Task::Handler { handler, args })",
        "branch_callback::Step::Done(value) => { self.finish_callback(callback.source, value, &mut result)",
    ):
        if " ".join(arm.split()).count(clause) != 1:
            sys.exit(f"review branch resumption at {clause}")
    # A residual may evaluate one further expression. Its frame must
    # forget that expression. A proof retry must consume its own frame.
    compact = " ".join(engine.split())
    for seam in (
        "branch_callback::prepare(&source, self.ctx) { let handler = source.handler(0);",
        "if let Some(right) = right { self.push_frame(Frame::DirectResidual { builtin, "
        "base, right: None, }); Control::Eval(right)",
        "self.push_frame(Frame::ProofRetry { builtin: *builtin, base, });",
        "let args = self.values.take_args(base).into_vec(); self.reflect(builtin, args, false, &mut result)",
    ):
        if compact.count(seam) != 1:
            sys.exit(f"review branch frame at {seam}")


def verify_branches(verus, src, work):
    engine = src / "normalization/execution.rs"
    check_frames(engine.read_text(encoding="utf-8"))
    source = (engine.with_suffix("") / "branch_callback.rs").read_text(encoding="utf-8")

    def check(name, rust):
        code = project(rust)
        path = work / (name + ".rs")
        path.write_text(code, encoding="utf-8")
        run = subprocess.run([verus, "--crate-type=lib", "--edition", "2024", path],
                             cwd=work, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        if name == "branch":
            if run.returncode or "1 verified, 0 errors" not in run.stdout:
                sys.exit(f"branch continuation failed\n{run.stdout}")
            return
        first = code[:code.index("    fn resume(")].count("\n") + 1
        failures = re.findall(r"error: postcondition not satisfied\n *--> .*?:(\d+):\d+", run.stdout)
        if not run.returncode or not any(int(n) >= first for n in failures):
            sys.exit(f"expected the resume contract to reject {name}\n{run.stdout}")

    check("branch", source)
    for name, old, new in (
        ("repeat_left", "left_body: Some(body),", "left_body: None,"),
        ("unbound_right", "right_name: Some(right_name),", "right_name: None,"),
        ("wrong_payload", "Some(payload),", "Some(right_name),"),
        ("ignore_type", "if !checked_reflected_type_equiv(&body,", "if false && !checked_reflected_type_equiv(&body,"),
        ("repeat_projected", "right: None,\n                    left: Some(body),",
         "right: Some(right),\n                    left: None,"),
        ("lose_projected", "Some(right),\n            ),", "Some(body),\n            ),"),
        ("drop_compiled", "if source.code.is_some() && as_checked_term_ref(&body).is_none()",
         "if false && source.code.is_some() && as_checked_term_ref(&body).is_none()"),
    ):
        prefix, resume = source.split("impl Finish {")
        check(name, prefix + "impl Finish {" + exactly(resume, old, new))
    print("Verified reflected branch continuations and rejected seven incorrect transitions.")
