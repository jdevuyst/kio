"""Compare complete name allocation generations against Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/backends/public_names.rs"
    text = src.read_text(encoding="utf-8")
    claim = definition(text, "pub(crate) struct PublicNameClaim {")
    epoch = definition(text, "fn allocate_public_name_epoch_overlapping<'a>(")
    compare(table, work, "allocation", "allocator.rs", claim + epoch)
    print("Rust and Lean agree on 5,184 name allocations, including exhaustion.")


if __name__ == "__main__":
    main()
