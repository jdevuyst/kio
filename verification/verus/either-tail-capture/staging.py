"""Check the order and origins of the lets inserted before sum dispatch."""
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


def extract(source):
    stage = body(source, "stage_call_value")
    stage = once(stage, "self.fresh_name()", "value.fresh")
    stage = once(stage, "name: name.clone(),", "name,")
    stage = once(stage, "            span: value.span(),\n", "")
    subject = body(source, "recover_or_stage_call_value")
    subject = once(subject, "&name, value.span()", "&name")
    recovery = body(source, "recover_either")
    # The three value slots have already been found in the typed packet.
    # Project the actual slot reads and the arguments to the arm collector.
    slots = re.findall(r"let (\w+) = value_arg\(values, (\d+)\)\?;", recovery)
    if len(slots) != 3:
        raise SystemExit("review the three arguments to __either__")
    start = "        let left_is_pure ="
    stop = "        let mut arms ="
    if recovery.count(start) != 1 or recovery.count(stop) != 1:
        raise SystemExit("review the handler staging boundary")
    plan = "".join(f"        let {name} = values[{i}];\n" for name, i in slots)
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
    if "Some(wrap_staged_values(staged, recovered))" not in body(source, "recover_either"):
        raise SystemExit("review the outer match wrapper")

    def check(name, code, subject=None):
        proof = extract(code)
        path = directory / f"staging_{name}.rs"
        path.write_text(proof, encoding="utf-8")
        run = subprocess.run(
            [verus, "--edition", "2024", "--crate-type=lib", path],
            cwd=directory, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        if subject is None:
            if run.returncode or "9 verified, 0 errors" not in run.stdout:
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
