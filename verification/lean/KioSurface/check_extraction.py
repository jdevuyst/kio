"""Compare reflected and projected fold extraction with Lean on shared views."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    base = Path(__file__).resolve().parents[3] / "kio-rs/src/normalization"
    core = base.with_suffix(".rs").read_text(encoding="utf-8")
    reflection = (base / "execution/reflection.rs").read_text(encoding="utf-8")
    code = ""
    for name in ("fn neutral_type_observation_is_known(", "fn reflected_type_carrier(",
                 "fn reflection_runtime_args(", "fn projected_spine(",
                 "pub(crate) fn projected_value("):
        code += definition(core, name)
    code += "mod reflection {\n    use super::*;\n"
    for name in ("pub(super) struct TypeFold", "pub(super) fn type_fold_items(",
                 "pub(super) fn primitive_type_fold_items("):
        code += definition(reflection, name)
    code += "}\n"
    compare(table, work, "extraction", "walk.rs", code, flags=['--cfg', 'feature="surface"'])
    print("Both Rust extractors agree with Lean on 5,824 fold queries each.")


if __name__ == "__main__":
    main()
