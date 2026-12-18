"""Check the production-derived certificate and its counterexamples."""
from hashlib import sha256
from pathlib import Path
import re
import subprocess
import sys
import tempfile

from staging import verify_staging

SUBJECT = Path(__file__).resolve().parent
REPO = SUBJECT.parents[2]
OWNER = REPO / "kio-rs/src/pass/structural_recovery.rs"
AST = REPO / "kio-rs/src/ast.rs"

# Include the branches whose recursive and projection semantics are audited
# manually. A change to an unproved branch still invalidates the certificate.
SOURCE_SEAMS = (
    ("empty memo initialization", "struct Recoverer<'a> {", "    fn fresh_name("),
    ("function lifetime", "    fn recover_fn_def(", "    fn recover_package_file("),
    ("handler classification", "fn handler_is_immediate_value(", "fn expr_is_immediate_value("),
    ("dispatch recovery", "    fn recover_either(", "    // ---- pattern: conditional"),
    ("argument packet", "fn call_callee(", "fn as_unary_fn("),
    ("candidate and walk", "fn as_unary_fn(", "/// The number of slots in a product type"),
)
AST_SEAMS = (
    ("Prime inhabitants", "impl Phase for Prime {", "/// Post-`Prime` structural IR"),
    ("path spelling", "impl PathSegment {", "// ---- Phase markers"),
    ("value parameter projection", "    pub fn value_params(", "    pub fn value_param_count("),
)
MUTANTS = (
    ("no-capture-guard",
     "            && !self.either_tail_is_captured(fr)\n", "",
     "fn can_flatten"),
    ("ignore-path",
     "                    self.captures.insert(*key, true);",
     "                    self.captures.insert(*key, false);",
     "fn visit_path"),
    ("skip-right-handler",
     "                    self.visit(right);", "",
     "fn visit_candidate"),
    ("mask-before-initializer",
     "                self.visit(value);\n"
     "                let shadowed = self.active.remove_entry(name.as_str());",
     "                let shadowed = self.active.remove_entry(name.as_str());\n"
     "                self.visit(value);",
     "fn visit_let"),
    ("skip-function-mask",
     "                    self.visit(body);\n                    self.active.extend(shadowed);",
     "                    self.active.extend(shadowed);\n                    self.visit(body);",
     "fn visit_function"),
    ("negate-memo-hit", "            return captured;", "            return !captured;",
     "fn either_tail_is_captured"),
    ("poison-next-query",
     "            return captured;",
     "            self.either_tail_captures.insert(key, !captured);\n            return captured;",
     "fn either_tail_is_captured"),
    ("negate-memo-miss",
     "        self.either_tail_captures[&key]\n",
     "        !self.either_tail_captures[&key]\n",
     "fn either_tail_is_captured"),
    ("staged-wrong-callee",
     "                    callee: Box::new(enriched_local_path(binding, span)),\n"
     "                    args: vec![CallArg::Value(enriched_local_path(&param, span))],",
     "                    callee: Box::new(enriched_local_path(&param, span)),\n"
     "                    args: vec![CallArg::Value(enriched_local_path(&param, span))],",
     "fn build_arm"),
    ("early-arm-pop",
     "            self.locals.push(param.to_owned());\n"
     "            let body = self.recover_expr(body);\n            self.locals.pop();",
     "            self.locals.push(param.to_owned());\n"
     "            self.locals.pop();\n            let body = self.recover_expr(body);",
     "fn build_arm"),
    ("unrestored-arm-scope",
     "            let body = self.recover_expr(body);\n            self.locals.pop();",
     "            let body = self.recover_expr(body);",
     "fn build_arm"),
    ("wrong-unit-test",
     "        } else if matches!(payload_ty, Type::Unit { .. })",
     "        } else if matches!(payload_ty, Type::Sum { .. })",
     "fn build_arm"),
    ("recover-handler-twice",
     "            let callee = self.recover_expr(handler);",
     "            self.recover_expr(handler);\n            let callee = self.recover_expr(handler);",
     "fn build_arm"),
    ("swap-handler-slots",
     "    Some((value_arg(values, 1)?, value_arg(values, 2)?))",
     "    Some((value_arg(values, 2)?, value_arg(values, 1)?))",
     "fn either_handler_args"),
    ("swap-immediate-forwarding",
     "        .then_some((param, left, right))",
     "        .then_some((param, right, left))",
     "fn immediate_either_continuation"),
    ("swap-inner-handlers",
     "                (inner_fl, None),\n                (inner_fr, None),",
     "                (inner_fr, None),\n                (inner_fl, None),",
     "fn collect_either_arms<'ty>"),
    ("peel-terminal-right-payload",
     "            let right = self.arm_from_handler(fr, fr_binding, right_ty);",
     "            let right = self.arm_from_handler(fr, fr_binding, left_ty);",
     "fn collect_either_arms<'ty>"),
)


def digests(source):
    result = []
    for text, seams in ((source, SOURCE_SEAMS), (AST.read_text(), AST_SEAMS)):
        for label, opener, closer in seams:
            if text.count(opener) != 1:
                raise SystemExit(f"cannot identify {label}")
            chunk = text.split(opener, 1)[1]
            if closer not in chunk:
                raise SystemExit(f"cannot identify end of {label}")
            body = opener + chunk.split(closer, 1)[0]
            result.append(f"{sha256(body.encode()).hexdigest()}  {label}")
    return "\n".join(result) + "\n"


def verify(verus, source, directory, name):
    input_path = directory / f"{name}.input.rs"
    input_path.write_text(source)
    proof = directory / f"{name}.rs"
    with proof.open("w") as output:
        subprocess.run(
            [sys.executable, SUBJECT / "extract.py", input_path],
            check=True,
            stdout=output,
        )
    result = subprocess.run(
        [verus, "--edition", "2024", "--triggers-mode", "silent", proof],
        cwd=directory,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    return result.returncode, result.stdout, proof.read_text()


def verify_slots(verus, directory):
    """Use one recursive rule for the two actual type lookup loops."""
    verify_slot(verus, directory, AST, "Sum", "right_spine_sum_slot_for_arity", "P", "    ")
    verify_slot(verus, directory, REPO / "kio-rs/src/backends/reconstruct.rs",
                "Product", "nth_product_slot_ty_for_arity", "Routed", "")


def verify_slot(verus, directory, path, node, name, phase, indent):
    source = path.read_text(encoding="utf-8")
    start = f"{indent}pub fn {name}("
    if source.count(start) != 1:
        raise SystemExit(f"expected one production {node} slot lookup")
    function, end, _ = source[source.index(start):].partition(f"\n{indent}}}\n")
    signature, body = function.split(f") -> Option<&Type<{phase}>> {{\n")
    if not end or signature.split() != (start + f" t: &Type<{phase}>, index: usize, arity: usize,").split():
        raise SystemExit(f"review the signature of the production {node} slot lookup")

    # Give the unused range variable a name so the proof can state how many
    # right links remain. The body, including early returns, comes from Rust.
    loop = "for _ in 0..index {"
    if body.count(loop) != 1:
        raise SystemExit(f"review the {node} slot loop invariant")
    body = body.replace(loop, """for k in 0..index
            invariant
                index < arity,
                slot(t, index as int, arity as int) == slot(cur, index - k, arity - k),
        {""")
    template = (SUBJECT / "slots.rs.in").read_text().replace("NODE", node)

    def check(name, code, failure=None):
        path = directory / f"{name}.rs"
        path.write_text(template.replace("BODY", code))
        run = subprocess.run(
            [verus, "--edition", "2024", "--crate-type=lib", path],
            cwd=directory, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )
        if failure is None:
            if run.returncode or "3 verified, 0 errors" not in run.stdout:
                raise SystemExit(f"{node} slot proof failed\n{run.stdout}")
        elif run.returncode == 0 or failure not in run.stdout:
            raise SystemExit(f"{name} did not fail its obligation\n{run.stdout}")

    check("slots", body)
    for name, old, new, failure in (
        ("past_end", "index >= arity", "index > arity", "invariant not satisfied"),
        ("stay_at_root", "cur = right", "cur = t", "invariant not satisfied"),
        ("drop_last", "Some(cur)", "None", "postcondition not satisfied"),
        ("take_whole", "Some(left)", "Some(cur)", "postcondition not satisfied"),
    ):
        if body.count(old) != 1:
            raise SystemExit(f"review the {node} slot mutation {name}")
        check(name, body.replace(old, new), failure)
    print(f"{node} slot lookup verified. Four incorrect projections rejected.")


def main():
    source = OWNER.read_text()
    if sys.argv[1:] == ["--reviewed-source-digests"]:
        print(digests(source), end="")
        return
    if len(sys.argv) != 2:
        raise SystemExit("usage: python3 check.py /absolute/path/to/verus")
    verus = str(Path(sys.argv[1]).resolve())
    if digests(source) != (SUBJECT / "reviewed-source.sha256").read_text():
        raise SystemExit("structural recovery changed; review the proof correspondence and source digests")
    with tempfile.TemporaryDirectory(prefix="kio-verus-either-tail-") as directory:
        scratch = Path(directory)
        verify_staging(verus, source, scratch)
        verify_slots(verus, scratch)
        code, result, _ = verify(verus, source, scratch, "actual")
        print(result, end="")
        if code != 0 or "24 verified, 0 errors" not in result:
            raise SystemExit("expected all 24 production guard checks to pass")
        for name, old, new, subject in MUTANTS:
            if source.count(old) != 1:
                raise SystemExit(f"mutant {name} has no unique production location")
            code, result, proof = verify(verus, source.replace(old, new), scratch, name)
            function = re.search(
                rf"^( *){re.escape(subject)}\(.*?^\1\}}", proof, re.MULTILINE | re.DOTALL
            )
            if function is None:
                raise SystemExit(f"cannot identify proof routine for mutant {name}")
            first_line = proof.count("\n", 0, function.start()) + 1
            last_line = proof.count("\n", 0, function.end()) + 1
            failed_lines = re.findall(
                r"error: (?:postcondition not satisfied|assertion failed)\n *--> .*?:(\d+):\d+",
                result,
            )
            if code == 0 or not any(first_line <= int(line) <= last_line for line in failed_lines):
                print(result, end="")
                raise SystemExit(f"mutant {name} did not fail the intended proof")
            print(f"{name}: corresponding proof rejected mutation")


if __name__ == "__main__":
    main()
