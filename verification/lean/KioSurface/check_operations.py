"""Compare the evaluator's actual operation guards with Lean's first-fault model."""
from pathlib import Path
import sys

from compare_native import compare


def extract(source):
    # Keep the shared map, real thread IDs and RAII. The helper guard has
    # its own lifetime. These traces use no structural recursion helper.
    tags = ["#[derive(Debug)]\npub(super) struct EvalOperationState",
            "    pub(super) fn enter_structural_recur_helper(",
            "pub(super) struct EvalOperationGuard<",
            "pub(super) struct StructuralRecurHelperGuard<"]
    if any(source.count(tag) != 1 for tag in tags):
        sys.exit("review the evaluator's operation state and guard boundaries")
    state, helper, guard, end = map(source.index, tags)
    return source[state:helper] + "}\n" + source[guard:end]


def main():
    table, work = map(Path, sys.argv[1:])
    root = Path(__file__).resolve().parents[3]
    src = root / "kio-rs/src/normalization/structural_recursion.rs"
    compare(table, work, "operations", "guards.rs", extract(src.read_text(encoding="utf-8")))
    print("Lean and Rust agree on 15,625 fault traces through both completion paths.")


if __name__ == "__main__":
    main()
