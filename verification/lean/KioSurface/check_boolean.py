"""Check the native Boolean operator and retained operand against Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/backends/boolean.rs"
    source = src.read_text(encoding="utf-8")
    body = "".join(definition(source, tag) for tag in (
        "pub(crate) enum NativeBoolean", "pub(crate) fn native_boolean", "fn same_bound_value("))
    compare(table, work, "boolean", "classifier.rs", body)
    print("Rust and Lean agree on 216 conditional shapes, including the retained operands.")


if __name__ == "__main__":
    main()
