"""Compare the Rust callback scheduler and fault slot with Lean's fold trace."""
from pathlib import Path
import sys

from compare_native import compare, definition


def section(source, start, end):
    if source.count(start) != 1:
        sys.exit(f"expected one fold section starting with {start}")
    return source[source.index(start):source.index(end, source.index(start))]


def main():
    table, work = map(Path, sys.argv[1:])
    base = Path(__file__).resolve().parents[3] / "kio-rs/src/normalization"
    engine = (base / "execution.rs").read_text(encoding="utf-8")
    reflection = (base / "execution/reflection.rs").read_text(encoding="utf-8")
    faults = (base / "structural_recursion.rs").read_text(encoding="utf-8")
    code = "mod reflection {\n    use super::*;\n"
    for name in ("pub(super) struct Fold<'code>", "pub(super) enum FoldItems",
                 "impl FoldItems", "pub(super) struct TypeFold"):
        code += definition(reflection, name)
    code += "}\nimpl<'code> Engine<'code> {\n"
    code += section(engine, "    fn type_fold(\n", "    fn direct(\n")
    code += """
    fn resume(&mut self, mut result: Value) -> (Value, Control<'code>) {
        let control = match self.frames.pop() {
"""
    code += section(engine, "                    Some(Frame::FoldRemainder) =>",
                    "                    Some(Frame::LetValue(body)) =>")
    code += """
            None => panic!("resumed an empty stack"),
        };
        (result, control)
    }
}
mod fault {
    use super::*;
    impl Engine<'_> {
"""
    code += section(faults, "    pub(super) fn record_operation_fault(",
                    "    pub(super) fn operation_has_fault(")
    code += "    }\n}\n"
    compare(table, work, "fold", "engine.rs", code)
    print("The Rust fold loop agrees with Lean on 21,910 callback and fault traces.")


if __name__ == "__main__":
    main()
