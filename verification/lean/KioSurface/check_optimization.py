"""Exercise production fusion guards, arm construction and projection ordering."""
from pathlib import Path
import sys

from compare_native import compare, definition


def rules(source):
    budget, = (line for line in source.splitlines()
               if line.startswith("const MATCH_FUSION_OUTER_BUDGET:"))
    names = ["can_fuse_matches", "match_fusion", "can_pick_with_leading_effects",
             "pick_with_leading_effects", "sequence_effects"]
    return budget + "\n" + "".join(definition(source, f"fn {name}(") for name in names)


def main():
    table, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/pass/optimize.rs"
    compare(table, work, "optimizer", "rules.rs", rules(src.read_text(encoding="utf-8")))
    print("Rust and Lean agree on 80 match decisions and 640 tuple projections.")


if __name__ == "__main__":
    main()
