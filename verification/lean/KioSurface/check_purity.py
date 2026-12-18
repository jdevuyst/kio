"""Exercise the production purity rules on the inputs classified by Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition


def rules(source):
    proof = "#[derive(Clone, Copy, PartialEq, Eq)]\n" + definition(source, "enum Proof {")
    return (proof + definition(source, "pub(crate) fn evaluation_is_pure<")
            + definition(source, "fn analyze<"))


def main():
    table, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/pass/purity.rs"
    compare(table, work, "purity", "analysis.rs", rules(src.read_text(encoding="utf-8")))


if __name__ == "__main__":
    main()
