"""Check the production-derived certificate and its counterexamples."""
from hashlib import sha256
from pathlib import Path
import re
import subprocess
import sys
import tempfile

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
        code, result, _ = verify(verus, source, scratch, "actual")
        print(result, end="")
        if code != 0:
            raise SystemExit("production guard failed verification")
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
