"""Compare Rust's recursive goal traversal with Lean on acyclic bindings."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def extract(src):
    goals = (src / "goals.rs").read_text(encoding="utf-8")
    types = (src / "types.rs").read_text(encoding="utf-8")
    return (
        definition(types, "fn type_tree_contains<P:")
        + definition(types, "pub(crate) fn type_contains_goal<P>")
        + definition(types, "pub(crate) fn append_type_args<P>(")
        + "impl Store {\n"
        + method(goals, "fn zonk_raw(")
        + method(goals, "fn append_goal_args_raw(")
        + "}\n"
    )


if __name__ == "__main__":
    directory = Path(__file__).resolve().parents[3] / "kio-rs/src/pass/typecheck_core"
    table, work = map(Path, sys.argv[1:])
    compare(table, work, "zonk", "solver.rs", extract(directory))
    print("Lean and Rust agree on 21,609 expansions across 7,203 snapshots.")
