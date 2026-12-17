"""Check the order and origins of the lets inserted before sum and Boolean dispatch."""
from pathlib import Path
import re
import subprocess


def body(source, name):
    tag = f"    fn {name}("
    if source.count(tag) != 1:
        raise SystemExit(f"expected one {name} method")
    return source.split(tag)[1].split("{\n", 1)[1].split("\n    }", 1)[0]


def once(source, old, new):
    if source.count(old) != 1:
        raise SystemExit(f"review staged operands at {old!r}")
    return source.replace(old, new)


def operands(text, group, size):
    slots = re.findall(r"let (\w+) = value_arg\(" + re.escape(group) + r", (\d+)\)\?;", text)
    if len(slots) != size:
        raise SystemExit(f"review the {size} value operands of {group}")
    return "".join(f"        let {name} = values[{i}];\n" for name, i in slots)


def conditional(source):
    recovery = body(source, "recover_conditional")
    start = recovery.index("        let then_is_pure =")
    end = recovery.index("        let recovered = Expr::EnrichedConditional")
    branches = re.search(
        r"cond: Box::new\((\w+)\),\s*"
        r"then_branch: Box::new\(self\.recover_branch_thunk\((\w+), (\w+)\.as_deref\(\)\)\),\s*"
        r"else_branch: Box::new\(self\.recover_branch_thunk\((\w+), (\w+)\.as_deref\(\)\)\),", recovery)
    if not branches:
        raise SystemExit("review the recovered conditional")
    test, left, lb, right, rb = branches.groups()
    return operands(recovery, "values", 3) + recovery[start:end] + f"""        Plan {{
            staged,
            subject: {test},
            left: ({left}.result, {lb}),
            right: ({right}.result, {rb}),
        }}"""


def short(source):
    recovery = body(source, "recover_short_circuit")
    start = recovery.index("        let mut staged =")
    end = recovery.index("        let right = self.recover_branch_thunk")
    plan = once(recovery[start:end], "matches!(left, Expr::Path { .. })", "left.path")
    plan = once(plan, "enriched_local_path(&name, left.span())", "enriched_local_path(&name)")
    if "let right = self.recover_branch_thunk(right, right_binding.as_deref());" not in recovery or (
        "Some(wrap_staged_values( staged, short_circuit_conditional(intrinsic, left, right, result_ty, e.span()), ))"
        not in " ".join(recovery.split())
    ):
        raise SystemExit("review the short-circuit branch bindings")
    choose = source.split("fn short_circuit_conditional(")[1].split("\n}", 1)[0]
    branches = re.findall(r'"__(and|or)__" => (\(.*?\)),\n', choose)
    if [op for op, _ in branches] != ["and", "or"]:
        raise SystemExit("review short-circuit polarity")
    uses = re.search(r"cond: Box::new\((\w+)\),\s*then_branch: Box::new\((\w+)\),\s*"
                     r"else_branch: Box::new\((\w+)\),", choose)
    if not uses:
        raise SystemExit("review the short-circuit conditional")
    test, yes, no = uses.groups()
    both = [args.replace("left.clone()", "left") for _, args in branches]
    return operands(recovery, "call.value_part", 2) + plan + f"""        let right = match right_binding {{
            Some(name) => Use::Binding(name),
            None => self.recover_expr(right),
        }};
        let (then_branch, else_branch) = if and {{ {both[0]} }} else {{ {both[1]} }};
        Short {{ staged, test: {test}, when_true: {yes}, when_false: {no} }}"""


def check_thunk(source):
    # A saved thunk must use its binding. An unbound literal contributes
    # the body itself. An unbound computation is invoked at the use site.
    # Drop only span and metadata fields, which do not select a branch.
    fields = ("source_trivia:", "occurrence:", "diagnostic:", "meta:", "ext:")
    skeleton = " ".join(line.strip() for line in body(source, "recover_branch_thunk").splitlines()
                        if not line.strip().startswith(fields))
    if skeleton != (
        "if let Some(binding) = binding { let span = thunk.span(); "
        "return Expr::Call { callee: Box::new(enriched_local_path(binding, span)), "
        "args: Vec::new(), }; } if let Some(body) = as_nullary_fn(thunk) { "
        "return self.recover_expr(body); } let span = thunk.span(); "
        "Expr::Call { callee: Box::new(self.recover_expr(thunk)), args: Vec::new(), }"
    ):
        raise SystemExit("review branch invocation against the recovered binding")
    literal = source.split("fn as_nullary_fn(")[1].split("\n}", 1)[0]
    if " ".join(literal.split("{\n", 1)[1].split()) != (
        "match e { Expr::FnExpr { sig, body, .. } if sig.params.is_empty() => Some(body), "
        "_ => None, }"
    ):
        raise SystemExit("review the literal thunk projection")


def extract(source):
    check_thunk(source)
    stage = body(source, "stage_call_value")
    stage = once(stage, "self.fresh_name()", "value.fresh")
    stage = once(stage, "name: name.clone(),", "name,")
    stage = once(stage, "            span: value.span(),\n", "")
    subject = body(source, "recover_or_stage_call_value")
    subject = once(subject, "&name, value.span()", "&name")
    recovery = body(source, "recover_either")
    # The three value slots have already been found in the typed packet.
    # Project the actual slot reads and the arguments to the arm collector.
    start = "        let left_is_pure ="
    stop = "        let mut arms ="
    if recovery.count(start) != 1 or recovery.count(stop) != 1:
        raise SystemExit("review the handler staging boundary")
    plan = operands(recovery, "values", 3)
    plan += recovery[recovery.index(start):recovery.index(stop)]
    arms = re.search(
        r"self\.collect_either_arms\(\s*"
        r"\((\w+), (\w+)\.as_deref\(\)\),\s*"
        r"\((\w+), (\w+)\.as_deref\(\)\),", recovery)
    subject_use = re.search(r"scrutinee: Box::new\((\w+)\)", recovery)
    if not arms or not subject_use:
        raise SystemExit("review the recovered match contents")
    left, lbind, right, rbind = arms.groups()
    plan += f"""        Plan {{
            staged,
            subject: {subject_use[1]},
            left: ({left}.result, {lbind}),
            right: ({right}.result, {rbind}),
        }}"""
    template = Path(__file__).with_name("staging.rs.in").read_text(encoding="utf-8")
    template = template.replace("COND", conditional(source)).replace("SHORT", short(source))
    return template.replace("STAGE", stage).replace("SUBJECT", subject).replace("PLAN", plan)


def verify_staging(verus, source, directory):
    # Reverse iteration and let construction correspond to order in
    # the template. Revisit that correspondence when the wrapper changes.
    wrapper = source.split("fn wrap_staged_values(")[1].split("\n}", 1)[0]
    for seam in (".into_iter() .rev() .fold(body, |body, staged| Expr::Let {",
                 "name: staged.name,", "value: Box::new(staged.value),",
                 "body: Box::new(body),"):
        if " ".join(wrapper.split()).count(seam) != 1:
            raise SystemExit("review the staging fold against fold_order")
    for method in ["recover_either", "recover_conditional"]:
        if "Some(wrap_staged_values(staged, recovered))" not in body(source, method):
            raise SystemExit(f"review the outer wrapper in {method}")

    def check(name, code, subject=None):
        proof = extract(code)
        path = directory / f"staging_{name}.rs"
        path.write_text(proof, encoding="utf-8")
        run = subprocess.run(
            [verus, "--edition", "2024", "--crate-type=lib", path],
            cwd=directory, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        if subject is None:
            if run.returncode or "12 verified, 0 errors" not in run.stdout:
                raise SystemExit(f"staging proof failed\n{run.stdout}")
            return
        first = proof.index(f"    fn {subject}(")
        last = proof.index("\n    }\n", first)
        lines = range(proof.count("\n", 0, first) + 1, proof.count("\n", 0, last) + 2)
        failures = re.findall(r"error: postcondition not satisfied\n *--> .*?:(\d+):\d+", run.stdout)
        if not run.returncode or not any(int(n) in lines for n in failures):
            raise SystemExit(f"{name} did not fail its staging guarantee\n{run.stdout}")
        print(f"{name}: rejected by {subject}")

    check("original", source)
    original = body(source, "recover_either")
    left = original.index("        let fl_binding =")
    right = original.index("        let fr_binding =")
    end = original.index("        let mut arms =")
    check("reversed_factories", once(source, original[left:end],
                                     original[right:end] + original[left:right]), "plan")
    for name, old, new, subject in (
        ("skip_subject", "!left_is_pure || !right_is_pure", "!left_is_pure && !right_is_pure", "plan"),
        ("wrong_slot", "let fl = value_arg(values, 1)?", "let fl = value_arg(values, 2)?", "plan"),
        ("swap_purity", "right_is_pure = self.evaluation_is_pure(fr)",
         "right_is_pure = self.evaluation_is_pure(fl)", "plan"),
        ("skip_factory", "if !left_is_pure {", "if left_is_pure {", "plan"),
        ("wrong_factory", "self.stage_call_value(fr,", "self.stage_call_value(fl,", "plan"),
        ("wrong_arm", "(fr, fr_binding.as_deref())", "(fr, fl_binding.as_deref())", "plan"),
        ("reverse_immediate", "if expr_is_immediate_value(value) {",
         "if !expr_is_immediate_value(value) {", "recover_or_stage_call_value"),
        ("wrong_use", "enriched_local_path(&name, value.span())",
         "enriched_local_path(&name, value.span()); self.recover_expr(value)",
         "recover_or_stage_call_value"),
    ):
        method = "recover_either" if subject == "plan" else subject
        original = body(source, method)
        check(name, once(source, original, once(original, old, new)), subject)

    for name, old, new in (
        ("if_wrong_test", "let cond = value_arg(values, 0)?", "let cond = value_arg(values, 1)?"),
        ("if_ignore_else", "!then_is_pure || !else_is_pure", "!then_is_pure"),
        ("if_wrong_thunk", "self.stage_call_value(else_thunk,", "self.stage_call_value(then_thunk,"),
        ("if_wrong_use", "else_thunk, else_binding.as_deref()", "else_thunk, then_binding.as_deref()"),
    ):
        original = body(source, "recover_conditional")
        check(name, once(source, original, once(original, old, new)), "conditional")

    for name, old, new in (
        ("and_wrong_arm", '"__and__" => (right, left.clone()),', '"__and__" => (left.clone(), right),'),
        ("or_loses_left", '"__or__" => (left.clone(), right),', '"__or__" => (right, right),'),
        ("logic_wrong_value", "let left = value_arg(call.value_part, 0)?",
         "let left = value_arg(call.value_part, 1)?"),
        ("logic_no_factory", "let right_binding = if self.evaluation_is_pure(right)",
         "let right_binding = if !self.evaluation_is_pure(right)"),
        ("logic_stage_right_twice", "let name = self.stage_call_value(left, &mut staged);",
         "let name = self.stage_call_value(right, &mut staged);"),
    ):
        check(name, once(source, old, new), "short")
