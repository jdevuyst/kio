"""Check the finite model, the actual surface source, and its compiler outcomes."""

import itertools
import re
import subprocess
import sys
from pathlib import Path


SUITE = Path(__file__).parent.resolve()
PROOF = SUITE / "PatternLet.lean"
LEAVES = {None: "omitted", "_": "hole", "concrete": "concrete"}
# Read the initializer from the complete source file. Bind each annotation
# to its own carrier and each identity body to its own lambda parameter.
BINDING = re.compile(
    r"  let \.\(f(?:: (_|Left -> Left))?, g(?:: (_|Right -> Right))?\) = "
    r"\(\.\(x(: Left)?\) \{ x \}, \.\(y(: Right)?\) \{ y \}\);"
)
PROBE = """mod api;
type { Left: . }
type { Right: . }
fn probe(a: Left, b: Right) -> Left & Right {
%s
  (f(a), g(b))
}
equiv preserves_pair(a: Left, _other: Left, b: Right) {
  probe(a, b);
  (a, b)
}
"""
MANIFEST = 'pkg probe;\nbridge { api }\nbuild { target kio-prime { out "image/" } }\n'


def require(condition, message):
    if not condition:
        sys.exit(message)


def invoke(argv, cwd):
    return subprocess.run(argv, cwd=cwd, text=True, stdout=subprocess.PIPE,
                          stderr=subprocess.STDOUT)


def expect(result, code, name, detail=""):
    require(result.returncode == code and detail in result.stdout,
            f"{name}: expected exit {code} {detail!r}, got {result.returncode}\n{result.stdout}")


def decode(source):
    lines = source.splitlines()
    match = BINDING.fullmatch(lines[4]) if len(lines) > 4 else None
    require(match and source == PROBE % match[0], "unexpected probe declarations or observation")
    left, right, x, y = match.groups()
    return (LEAVES["concrete" if left == "Left -> Left" else left],
            LEAVES["concrete" if right == "Right -> Right" else right],
            "typed" if x else "bare", "typed" if y else "bare")


def check_source(source, case_name):
    return "-".join(decode(source)) == case_name


def check_emission(cases):
    expected_rows = set(itertools.product(LEAVES.values(), LEAVES.values(),
                                          ("bare", "typed"), ("bare", "typed")))
    rows = set()
    for case in sorted(cases.iterdir()):
        source = (case / "api.kio").read_text()
        require(check_source(source, case.name), f"{case.name}: rendered row does not match model")
        require((case / "probe.pkg.kio").read_text() == MANIFEST,
                f"{case.name}: unexpected compiler inputs")
        rows.add(decode(source))
    require(rows == expected_rows, f"missing source rows: {sorted(expected_rows - rows)}")

    # Erase an explicit hole while retaining the directory's original row name.
    case = cases / "concrete-hole-bare-typed"
    source = (case / "api.kio").read_text()
    mutant = source.replace("g: _)", "g)")
    require(decode(mutant) == ("concrete", "omitted", "bare", "typed") and
            not check_source(mutant, case.name), "renderer mutation did not erase the hole axis")


def check_model_mutation(lean, work):
    pattern = "(decide (r.leftLeaf = .concrete) && decide (r.rightLeaf = .concrete))"
    mutant = "(decide (r.leftLeaf = .concrete) || decide (r.rightLeaf = .concrete))"
    source = PROOF.read_text()
    require(source.count(pattern) == 1, "update the partial-pattern mutation")
    source = source.replace(pattern, mutant)
    prefix, proof = source.split("theorem admit_iff", 1)
    control = work / "Control.lean"
    control.write_text(prefix + """
example : admit ⟨.concrete, .hole, false, true⟩ = true := by decide
example : ¬ Admitted ⟨.concrete, .hole, false, true⟩ := by
  intro h
  cases h with
  | check h => cases h
  | synth h => cases h
end PatternLet
""")
    expect(invoke([lean, "-DwarningAsError=true", control.name], work), 0,
           "partial-pattern mutant accepts a rejected row")
    proof_start = prefix.count("\n") + 1
    proof_end = proof_start + proof.split("private def leaves", 1)[0].count("\n")
    mutant_file = work / "Mutant.lean"
    mutant_file.write_text(source)
    result = invoke([lean, "-DwarningAsError=true", mutant_file.name], work)
    errors = re.findall(r"^Mutant\.lean:(\d+):\d+: error:", result.stdout, re.MULTILINE)
    require(result.returncode == 1 and any(proof_start <= int(n) < proof_end for n in errors),
            f"partial-pattern mutant did not fail at admit_iff\n{result.stdout}")


def check_compilers(full, prime, cases, work):
    accepted = 0
    rejected = 0
    for case in sorted(cases.iterdir()):
        code = int((case / "expected.exit").read_text())
        result = invoke([full, "test", "--no-cache"], case)
        if code == 0:
            expect(result, 0, case.name, "1/1 equiv block passed")
            expect(invoke([full, "build", "--no-cache", "kio-prime"], case), 0, case.name)
            expect(invoke([prime, "check", "--no-cache"], case / "image"), 0, case.name)
            accepted += 1
        elif code == 14:
            expect(result, 14, case.name)
            rejected += 1
        else:
            sys.exit(f"{case.name}: model gave unexpected code {code}")
    require((accepted, rejected) == (12, 24), "unexpected model acceptance counts")

    # Show that the positive observations really evaluate the pair: replacing
    # the expected left value by another of the same type still typechecks.
    case = cases / "concrete-concrete-bare-bare"
    control = work / "WrongResult"
    control.mkdir()
    (control / "probe.pkg.kio").write_text(MANIFEST)
    source = (case / "api.kio").read_text()
    before = "  (a, b)\n}"
    require(source.count(before) == 1, "update the result mutation")
    (control / "api.kio").write_text(source.replace(before, "  (_other, b)\n}"))
    expect(invoke([full, "check", "--no-cache"], control), 0, "result mutant typing")
    expect(invoke([full, "test", "--no-cache"], control), 50, "result mutant observation")
    print(f"surface product lets: {accepted} equiv and emitted Kio′ checks, {rejected} type errors")


if __name__ == "__main__":
    lean, root, *compilers = sys.argv[1:]
    work = Path(root) / "surface-let"
    work.mkdir()
    cases = work / "cases"
    driver = Path(root) / "drivers/surface-let/PatternLet.olean"
    driver.parent.mkdir(parents=True)
    result = invoke([lean, "-DwarningAsError=true", "-R", SUITE.parent, "-o", driver,
                     "--run", PROOF, cases], work)
    expect(result, 0, "surface product-let proof")
    require(result.stdout == (SUITE / "axioms.expected").read_text(),
            f"unexpected proof assumptions\n{result.stdout}")
    with (Path(root) / "checked").open("a") as record:
        for source in (PROOF, SUITE / "axioms.expected"):
            print(source.relative_to(SUITE.parent).as_posix(), file=record)
    check_emission(cases)
    check_model_mutation(lean, work)
    print("surface product lets: 36 decoded source rows; model and renderer mutations detected")
    if compilers:
        full, prime = compilers
        check_compilers(full, prime, cases, work)
