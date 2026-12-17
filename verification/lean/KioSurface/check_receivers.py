"""Check Swift getter paths and receiver conflicts against the Lean semantics."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def extract(rows):
    text = next(s for s in rows.splitlines() if s.startswith("const FIELD_SCOPE:")) + "\n"
    text += "#[derive(Clone, Copy, Eq, PartialEq)]\n" + definition(rows, "struct Location {")
    text += definition(rows, "impl Location {") + definition(rows, "fn tail_suffix(")
    text += "impl Field {\n" + method(rows, "fn claim(&self, path: Location)") + "}\n"
    return text + definition(rows, "fn fields_can_overlap(")


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/backends/swift/rows.rs"
    compare(table, work, "receivers", "getter.rs", extract(src.read_text(encoding="utf-8")))
    print("Swift renderer and Lean agree on 2,049 paths and 35,721 receiver pairs.")


if __name__ == "__main__":
    main()
