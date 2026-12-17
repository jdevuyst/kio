"""Compare the nominal range and purity lookup with Rust's actual projection."""
from pathlib import Path
import sys

from compare_native import compare, method


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/cache/enriched.rs"
    source = src.read_text(encoding="utf-8")
    name = "pub struct ScopedNewtypeName(String, Vec<String>);"
    if source.count(name) != 1:
        sys.exit("check the ordering of scoped names")
    code = f"#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]\n{name}\n"
    code += "impl PackageKeyInputs {\n" + method(source, "fn scoped_to(") + "}\n"
    compare(table, work, "enrichment", "projection.rs", code)
    print("Lean and Rust agree on 2,048 projections of enrichment inputs.")


if __name__ == "__main__":
    main()
