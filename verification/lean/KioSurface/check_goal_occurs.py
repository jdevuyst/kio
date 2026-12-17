"""Check the solver's occurrence walk, including nested type arguments."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def solver(src):
    return (
        definition(src, "enum TypeWalkEvent<'a> {")
        + definition(src, "fn for_each_type_event<'a>(")
        + definition(src, "pub(super) fn goal_refs(")
        + "impl Store {\n" + method(src, "fn occurs(") + "}\n"
    )


if __name__ == "__main__":
    source = Path(__file__).resolve().parents[3] / "kio-rs/src/pass/typecheck_core/goals.rs"
    table, build = map(Path, sys.argv[1:])
    compare(table, build, "goal_occurs", "solver.rs", solver(source.read_text(encoding="utf-8")),
            flags=("-O",))
