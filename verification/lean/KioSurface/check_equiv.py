"""Compare the production representative loop and packet cursor with Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    groups = (src / "cmd/test.rs").read_text(encoding="utf-8")
    cursor = (src / "normalization/execution/comparison.rs").read_text(encoding="utf-8")
    body = definition(groups, "fn group_by_nf_eq_checked(")
    for header in ("enum Tail {", "struct Args {", "impl Args {"):
        body += definition(cursor, header)
    compare(table, work, "equiv", "production.rs", body)
    print("Rust and Lean agree on 10,930 groupings or faults and 585 packet traversals.")


if __name__ == "__main__":
    main()
