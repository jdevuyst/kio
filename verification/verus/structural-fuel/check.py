"""Verify the evaluator's three worklists and the bounds at the callback."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from branches import verify_branches


def once(text, old, new):
    if text.count(old) != 1:
        sys.exit(f"expected exactly one {old!r} in the fuel verification subject")
    return text.replace(old, new)


def body(source, name, indent=""):
    marker = f"fn {name}("
    if source.count(marker) != 1:
        sys.exit(f"expected one {name} function")
    return source.split(marker)[1].split("{\n", 1)[1].split("\n" + indent + "}", 1)[0]


def evaluator(source):
    walk = body(source, "fuel_measure_with_mode")
    # Verify the full evaluator. Reduced values have no Projected variant
    # and their data never has the fills capability.
    if walk.count('#[cfg(feature = "surface")]') != 2:
        sys.exit("review conditional fuel cases")
    walk = once(walk, "pending.extend(data.args().iter().rev().map(|arg| (arg, true)));",
                "extend(&mut pending, data.args(), mode);")
    return once(walk, "while let Some((value, nested_in_data)) = pending.pop() {", """\
assert(pending@ == seq![(value, false)]);
    assert(pending@.drop_last() =~= Seq::empty());
    assert(pending@.last() == (value, false));
    assert(stack(pending@.drop_last(), mode) == empty());
    assert(stack(pending@, mode) == tree(value, false, mode));
    while let Some((value, nested_in_data)) = pending.pop()
        invariant answer(total, stack(pending@, mode)) == answer(0, tree(root, false, mode)),
        ensures Some(total) == answer(0, tree(root, false, mode)),
        decreases stack(pending@, mode).visits,
    {""")


def projection(source):
    walk = body(source, "projected_type_measure")
    walk = once(walk, "pending.extend(args.iter().rev())",
                "extend_types(&mut pending, args, unresolved_children_are_zero)")
    walk = once(walk, "while let Some(ty) = pending.pop() {", """\
let ghost init = unresolved_children_are_zero;
    assert(pending@.last() == root);
    assert(pending@.drop_last() =~= Seq::empty());
    assert(type_stack(pending@.drop_last(), init) == empty());
    while let Some(ty) = pending.pop()
        invariant
            init == unresolved_children_are_zero,
            answer(total, type_stack(pending@, init)) == answer(0, projected(root, init)),
        ensures Some(total) == answer(0, projected(root, init)),
        decreases type_stack(pending@, init).visits,
    {""")
    for child in ("left", "right"):
        push = f"pending.push({child});"
        walk = once(walk, push, f"proof {{ push_law(pending@, {child}, init); }}\n                {push}")
    return once(walk, "=> pending.push(body),",
                "=> { proof { push_law(pending@, body, init); } pending.push(body); },")


def descent(source):
    # Verus does not provide Option::filter. Expand its two cases while
    # preserving both the measurement call and the predicate.
    text = body(source, "descending_fuel_measure").strip()
    match = re.fullmatch(r"(fuel_measure\(fuel, ctx\))\.filter\(\|next\| (.+)\)", text)
    if not match:
        sys.exit("review the descent filter")
    return f"""    match {match[1]} {{
        None => None,
        Some(n) => {{
            let next = &n;
            if {match[2]} {{ Some(n) }} else {{ None }}
        }}
    }}"""


def constructors(text, name):
    """Fail closed when the simplified carriers drift from the Rust enums."""
    blocks = re.findall(rf"^(?:pub )?enum {name}\b[^\n]*\{{\n(.*?)^\}}", text, re.M | re.S)
    if len(blocks) != 1:
        sys.exit(f"expected one {name} declaration")
    names = re.findall(r"^    ([A-Z]\w*)\b", blocks[0], re.M)
    if not names or len(set(names)) != len(names):
        sys.exit(f"cannot inventory {name}")
    return set(names)


def materialization(aliases):
    walk = body(aliases, "materialized_node_measure", "    ")
    # Supply one node for each view reached with its own binding context.
    # Guard every abstraction of a context or arena operation.
    walk = once(walk, "while let Some(mut view) = pending.pop() {\n            loop {", """
        assert(pending@.last() == root);
        assert(pending@.drop_last() =~= Seq::empty());
        assert(views(pending@.drop_last(), initial) == empty());
        while let Some(mut view) = pending.pop()
            invariant answer(total, views(pending@, initial)) == answer(0, unfolded(root, initial)),
            ensures Some(total) == answer(0, unfolded(root, initial)),
            decreases views(pending@, initial).visits,
        {
            let ghost work = views(pending@, initial).visits + unfolded(view, initial).visits;
            loop
                invariant_except_break
                    work >= views(pending@, initial).visits + unfolded(view, initial).visits,
                    answer(total, plus(unfolded(view, initial), views(pending@, initial))) ==
                        answer(0, unfolded(root, initial)),
                ensures
                    views(pending@, initial).visits < work,
                    answer(total, views(pending@, initial)) == answer(0, unfolded(root, initial)),
                decreases unfolded(view, initial).visits,
            {""")
    walk = once(walk, "match view.ty {", "match view {")
    assertion = "debug_assert_eq!(self.arg_rope_len(view.appended), 0);"
    if walk.count(assertion) != 4:
        sys.exit("review non-applications in the alias materializer")
    walk = walk.replace(assertion, "")
    walk = once(walk, "Forall { param, body, .. }", "Forall { body, .. }")
    walk = once(walk, """let mut context = self.context(view.context).clone();
                        let key = AliasBorrowedName(param.name.as_str());
                        context.protected = context
                            .protected
                            .remove(&key)
                            .insert_with(key, param.name.clone(), |left, right| left == right)
                            .expect("a structural binder has one protected spelling");
                        let context = self.alloc_context(context);""", "")
    for child in ("left", "right", "param", "ret", "body"):
        context = "context" if child == "body" else "context: view.context"
        walk = once(walk, f"""pending.push(AliasVirtualView {{
                            ty: {child},
                            {context},
                            appended: AliasArgRopeId(0),
                            application_span: {child}.span(),
                        }});""", f"""proof {{ push_view(pending@, {child}, initial); }}
                        pending.push(&**{child});""")
    walk = once(walk, "Path { segments, args, .. }", "Path { segments, args, appended, redirect }")
    walk = once(walk, "Goal { args, .. }", "Goal { args, appended }")
    walk = once(walk, "self.redirect_path(view, segments, args)", "redirect")
    walk = once(walk, "let context = self.context(view.context);", "")
    walk = once(walk, "if let [head] = segments.as_slice()", "if segments.bare")
    walk = once(walk, "neutral_heads.contains(head.as_str())", "segments.neutral")
    walk = once(walk, "context.ambient_protected.contains(head.as_str())", "segments.ambient")
    walk = once(walk, """context
                                .protected
                                .get(&AliasBorrowedName(head.as_str()))
                                .is_none()""", "!segments.bound")
    extension = """for id in self.collect_arg_views(view.appended).into_iter().rev() {
                            pending.push(self.views[id.0]);
                        }
                        for argument in args.iter().rev() {
                            pending.push(AliasVirtualView {
                                ty: argument,
                                context: view.context,
                                appended: AliasArgRopeId(0),
                                application_span: argument.span(),
                            });
                        }"""
    if walk.count(extension) != 2:
        sys.exit("review native and appended alias arguments")
    walk = walk.replace(extension, """extend_views(&mut pending, appended, initial);
                        extend_views(&mut pending, args, initial);""")
    return walk.replace("AliasPathRedirect::", "Redirect::").replace("crate::ast::Type::", "ViewTy::")


def reflected(here, src, budget):
    aliases = (src / "pass/typecheck_core/aliases.rs").read_text(encoding="utf-8")
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    template = (here / "aliases.rs.in").read_text(encoding="utf-8")
    diff = constructors(ast, "Type") ^ constructors(template, "ViewTy")
    if diff:
        sys.exit(f"review reflected fuel cases for {sorted(diff)}")
    program = once(template, "MATERIALIZED", materialization(aliases))
    return "use vstd::prelude::*;\nverus! {\n" + budget + program + "}\n"


def task_packets(execution, recur, template):
    # Entry supplies the initial reading alongside an activity guard.
    # The guard is used for cache eligibility and is absent from Task.
    enter = body(recur, "enter_structural_recur_helper", "    ")
    if (not enter.strip().startswith("let measure = initial_fuel_measure(fuel, self)?;")
            or len(re.findall(r"\bmeasure\b", enter)) != 2
            or not re.search(r"Some\(\(\s*measure,\s*StructuralRecurHelperGuard \{[^{}]*\},\s*\)\)\s*$", enter)):
        sys.exit("review the source of the initial callback bounds")
    if body(execution, "task", "    ").split() != ["self.tasks.push(task);", "Control::Task"]:
        sys.exit("review how a handler is queued")
    start = body(execution, "structural_recur", "    ")
    start = once(start, "self.ctx.enter_structural_recur_helper(&fuel)",
                 "initial_fuel_measure(&fuel, ctx)")
    start = once(start, """Some((measure, guard)) => {
                self.helpers.push(guard);
                self.push_frame(Frame::StructuralHelper);""", "Some(measure) => {")
    start = once(start, """None => {
                *result =
                    structural_recur_fault(structural_recur_initial_rejected_value(), self.ctx);
                Control::Return
            }""", "None => None,")

    # The second path starts after a callback receives its two operands.
    # Rejection records a fault and schedules no handler.
    pattern = r"if let Value::StructuralRecur \{([^}]+)\} = callee\n        \{(.*?)\n        \}"
    matches = re.findall(pattern, execution, re.S)
    if len(matches) != 1:
        sys.exit("review the evaluator's recursive call site")
    fields, called = matches[0]
    split, sep, run = called.partition("            if let Some(next)")
    if not sep or not re.fullmatch(
            r"\s*let \(fuel, input\) = match args\.into_product_pair_or_vec\(\) \{\s*"
            r"Ok\(pair\) => pair,\s*Err\(args\) => \{.*?return Control::Return;\s*\}\s*\};\s*",
            split, re.S):
        sys.exit("review the supplied fuel and state")
    advance = "let Callback {" + fields + "} = callee;\nif let Some(next)" + run
    advance = once(advance, "structural_recursion::descending_fuel_measure(", "descending_fuel_measure(")
    advance = once(advance, """*result = structural_recur_fault(
                Value::Stuck(
                    EvalRef::new(Value::StructuralRecur {
                        root_measure,
                        current_measure,
                        step,
                    }),
                    vec![fuel, input].into(),
                ),
                self.ctx,
            );
            return Control::Return;""", "None")
    advance = once(advance, "self.ctx", "ctx")

    def task(text):
        # A handle and its clone name the same step. Use a tuple for
        # the three differently typed operands of the homogeneous array.
        text = once(text, "Value::StructuralRecur", "Callback")
        text = once(text, "self.task(", "Some(")
        text = once(text, "EvalArgs::Three([", "(")
        return once(text, "]),", "),")

    start = once(start, "EvalRef::new(step.clone())", "step")
    advance = once(advance, "step.unwrap_or_clone()", "step")
    return once(once(template, "START", task(start)), "ADVANCE", task(advance))


def reflected_arity(parent):
    # The local environment owns only a bare, unqualified head. Supply the
    # lookup and canonical kind as inputs, leaving the precedence in Rust.
    code = body(parent, "reflected_type_arity")
    start = """    let ty = unfold_reflected_carrier(ty, ctx);
    if let Type::Path { segments, args, .. } = ty.as_type()
        && let [head] = segments.as_slice()
        && let Some(variable) = ty.environment.get(head.as_str())
    {"""
    code = once(code, start, """    if let ReflectedHead::Path { segments, args, binding } = ty {
        if segments.len() == 1 {
            if let Some(variable) = binding {""")
    code = once(code, "    }\n    type_arity_of_type(ty.as_type(), ctx)",
                "            }\n        }\n    }\n    canonical")
    return code


def subject(here, src, budget):
    recur = (src / "normalization/structural_recursion.rs").read_text(encoding="utf-8")
    parent = (src / "normalization.rs").read_text(encoding="utf-8")
    fills = (src / "pass/typecheck_core/apply/fills.rs").read_text(encoding="utf-8")
    arity = re.findall(r'Some\(Value::ReflTypeArity\((as_refl_type_arity\(prev\)\? [^()]+)\)\)', parent)
    if len(arity) != 1:
        sys.exit("expected one arity successor")
    proof = (here / "fuel.rs.in").read_text(encoding="utf-8")
    proof = once(proof, "BUDGET", budget)
    execution = (src / "normalization/execution.rs").read_text(encoding="utf-8")
    proof = task_packets(execution, recur, proof)
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    for name, source in (("Type", ast), ("Value", parent), ("ProjectedValueKind", fills)):
        diff = constructors(source, name) ^ constructors(proof, name)
        if diff:
            sys.exit(f"review {name} fuel cases for {sorted(diff)}")
    for key, code in (
        ("REMAINING", reflected_arity(parent)),
        ("ARITY", once(arity[0], "as_refl_type_arity(prev)?", "prev")),
        ("INITIAL", body(recur, "initial_fuel_measure")),
        ("RECURSIVE", body(recur, "fuel_measure")),
        ("DESCENT", descent(recur)),
        ("BODY", evaluator(recur)),
        ("ENTRY_METHOD", body(fills, "initial_structural_measure", "    ")),
        ("EDGE_METHOD", body(fills, "structural_measure", "    ")),
        ("PROJECT", projection(fills)),
    ):
        proof = once(proof, key, code.replace("crate::ast::Type", "Type"))
    return proof


def verify(exe, folder, source, name, failure=None, *, alias=False):
    path = folder / f"{name}.rs"
    path.write_text(source, encoding="utf-8")
    expected = 9 if alias else 32
    # The nested loop must discharge both its progress and its exit obligations.
    options = ["--rlimit", "120"] if alias else []
    run = subprocess.run([exe, *options, "--edition", "2024", "--crate-type=lib", "--cfg", 'feature="surface"', path],
                         text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if failure:
        if run.returncode == 0 or failure not in run.stdout:
            sys.exit(f"expected {name} to violate {failure}\n{run.stdout}")
    elif run.returncode or f"verification results:: {expected} verified, 0 errors" not in run.stdout.splitlines():
        sys.exit(f"expected all fuel checks\n{run.stdout}")


def main():
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src"
    budget = (here / "budget.rs.in").read_text(encoding="utf-8")
    proof = subject(here, src, budget)
    views = reflected(here, src, budget)
    invariant = "invariant not satisfied"
    result = "postcondition not satisfied"
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        verify_branches(sys.argv[1], src, work)
        verify(sys.argv[1], work, proof, "original")
        for name, old, new, failure in (
            ("no_arity_consumption", "variable.arity.saturating_sub(args.len())", "variable.arity", result),
            ("local_qualified_head", "if segments.len() == 1 {", "if segments.len() >= 1 {", result),
            ("zero_canonical_arity", "    canonical\n}", "    0\n}", result),
            ("entry_slot", "current_measure: measure,", "current_measure: 0,", result),
            ("restore_parent", "current_measure: next,", "current_measure,", result),
            ("replace_root", "root_measure,\n                    current_measure: next,",
             "root_measure: current_measure,\n                    current_measure: next,", result),
            ("wrong_step", "step: step.clone(),", "step: 0,", result),
            ("exchange_operands", "args: (recur, fuel, input),\n                });",
             "args: (recur, input, fuel),\n                });", result),
            ("weak_root", "*next < root_measure", "*next <= root_measure", result),
            ("weak_current", "*next < current_measure", "*next <= current_measure", result),
            ("lost_contribution", "total.checked_add(measure)?", "total", invariant),
            ("missing_successor", "arity.checked_add(1)?", "*arity", invariant),
            ("skip_fields", "extend(&mut pending, data.args(), mode);", "", invariant),
            ("open_handle", "Value::ReflType(_) if nested_in_data => 1,", "", result),
            ("partial_edge", "projected.structural_measure()?", "projected.initial_structural_measure()?", result),
            ("skip_arguments", "extend_types(&mut pending, args, unresolved_children_are_zero)", "()", invariant),
            ("count_hole", "if unresolved_children_are_zero {", "if false {", result),
        ):
            verify(sys.argv[1], work, once(proof, old, new), name, failure)
        verify(sys.argv[1], work, views, "alias_walk", alias=True)
        for name, old, new, failure in (
            ("discard_redirect", "continue;", "break;", invariant),
            ("ignore_binder", "!segments.bound", "true", result),
            ("accept_neutral_edge", "if !initial {", "if false {", invariant),
            ("drop_appended", "extend_views(&mut pending, appended, initial);", "", invariant),
        ):
            changed = views.replace(old, new)
            if views.count(old) != (2 if name == "drop_appended" else 1):
                sys.exit(f"review alias control {name}")
            verify(sys.argv[1], work, changed, name, failure, alias=True)
    print("Verified value, projected and reflected fuel walks, callback tasks and reflected arity operations.")


if __name__ == "__main__":
    main()
