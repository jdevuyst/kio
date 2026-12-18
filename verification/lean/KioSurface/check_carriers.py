"""Compare carrier skeletons, kinds, captures and names to the compiler."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/backends/value_plan.rs"
    plan = src.read_text(encoding="utf-8")
    code = definition(plan, "pub(crate) fn canonical_stage_symbol(")
    code += definition(plan, "fn write_kind_identity(")
    for item in ["enum ValueCapture", "struct ValueStageShape", "enum ValueUse",
                 "struct ValuePlan"]:
        code += "#[derive(Clone, Debug, Eq, PartialEq)]\n"
        code += definition(plan, f"pub(crate) {item} {{")
    code += "impl ValuePlan {\n"
    for operation in ["fn stage_shape<E>(", "fn kind<E>(", "fn free_binders(",
                      "fn identity(", "fn use_at(", "fn binder("]:
        code += method(plan, "pub(crate) " + operation)
    code += method(plan, "fn push(") + "}\n"
    rank = (src.parent / "rust/rank_n.rs").read_text(encoding="utf-8")
    code += "mod rust_stage {\n"
    code += "#[derive(Clone, Copy, Debug, Eq, PartialEq)]\n"
    code += definition(rank, "enum Kind {")
    code += "#[derive(Clone)]\n" + definition(rank, "enum Marker {")
    code += definition(rank, "impl Marker {")
    code += "#[derive(Clone, Debug, Eq, PartialEq)]\n"
    code += definition(rank, "pub(super) struct Family {")
    code += "impl Builder<'_> {\n" + method(rank, "fn marker(") + "}\n"
    code += Path(__file__).with_name("rust_stage.rs").read_text(encoding="utf-8")
    code += "}\n"
    compare(table, work, "carriers", "planner.rs", code)


if __name__ == "__main__":
    main()
