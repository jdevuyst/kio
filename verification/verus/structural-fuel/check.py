"""Check the evaluator's production arithmetic and descent predicate in Verus."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def expression(source, pattern):
    hits = re.findall(pattern, source)
    if len(hits) != 1:
        sys.exit(f"expected one production expression matching {pattern!r}")
    return hits[0]


def verify(exe, folder, source, name, negative=False):
    path = folder / f"{name}.rs"
    path.write_text(source, encoding="utf-8")
    run = subprocess.run([exe, "--edition", "2024", "--crate-type=lib", path],
                         text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if negative:
        if run.returncode == 0 or "postcondition not satisfied" not in run.stdout:
            sys.exit(f"expected {name} to violate its postcondition\n{run.stdout}")
    elif run.returncode or "4 verified, 0 errors" not in run.stdout:
        sys.exit(f"expected all four production checks\n{run.stdout}")


def main():
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src"
    recur = (src / "normalization/structural_recursion.rs").read_text(encoding="utf-8")
    parent = (src / "normalization.rs").read_text(encoding="utf-8")
    predicate = expression(recur, r"fuel_measure\(fuel, ctx\)\.filter\(\|next\| ([^\n]+)\)")
    successor = expression(recur, r"Value::ReflTypeArity\(arity\) => (.+?)\?,")
    addition = expression(recur, r"total = ([^\n]+?)\?;")
    # The successful extraction supplies a usize. Check the operation on it.
    arity = expression(parent, r'Some\(Value::ReflTypeArity\((as_refl_type_arity\(prev\)\? [^()]+)\)\)')
    template = (here / "fuel.rs.in").read_text(encoding="utf-8")
    proof = (template.replace("DESCENT", predicate).replace("SUCCESSOR", successor)
             .replace("ADD", addition).replace("ARITY", arity.replace("as_refl_type_arity(prev)?", "prev")))
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        verify(sys.argv[1], work, proof, "original")
        for bound in ("current_measure", "root_measure"):
            weaker = proof.replace(f"*next < {bound}", f"*next <= {bound}")
            verify(sys.argv[1], work, weaker, "weaker_" + bound, True)
        verify(sys.argv[1], work, proof.replace(addition, "Some(total)"), "lost_contribution", True)
        verify(sys.argv[1], work, proof.replace(successor, "Some(*arity)"), "missing_successor", True)
    print("Verified fuel arithmetic, both strict bounds and representable arity successor.")


if __name__ == "__main__":
    main()
