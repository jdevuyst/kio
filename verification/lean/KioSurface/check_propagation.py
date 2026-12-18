"""Compare both Haskell propagation loops against the same Lean reachability relation."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def rules(source):
    effects = method(source, "fn compute_effects(&mut self)")
    start = effects.index("let mut effectful: BTreeSet<String> = direct")
    return (
        "#[derive(Clone, Copy, PartialEq, Eq)]\n" + definition(source, "enum Effect {")
        + "impl Context { fn fill(&mut self, direct: HashMap<String,bool>, "
        "callees: HashMap<String,BTreeSet<String>>) {\n" + effects[start:] + "}\n"
        + definition(source, "fn propagate_exact_constraints(")
    )


def main():
    table, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/backends/haskell/native.rs"
    compare(table, work, "propagation", "closure.rs", rules(src.read_text(encoding="utf-8")))


if __name__ == "__main__":
    main()
