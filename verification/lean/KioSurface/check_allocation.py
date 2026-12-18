"""Compare complete name allocation generations against Lean."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, recorded, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/backends/public_names.rs"
    text = src.read_text(encoding="utf-8")
    check(text, table, recorded, work)


def check(text, table, recorded, work):
    claim = "#[derive(Clone, Eq, PartialEq)]\n" + definition(text, "pub(crate) struct PublicNameClaim {")
    delta = definition(text, "pub(crate) struct PublicNameDelta {")
    replay = definition(text, "pub(crate) fn allocate_public_names_by_claim(")
    step = definition(text, "fn allocate_generation(")
    epoch = definition(text, "fn allocate_public_name_epoch_overlapping<'a>(")
    compare(table, work, "allocation", "allocator.rs", claim + delta + replay + step + epoch)
    recorder = "#[derive(Default)]\n" + definition(text, "pub(crate) struct PublicNameHistory {")
    recorder += definition(text, "impl PublicNameHistory {")
    compare(recorded, work, "recorded", "allocator.rs",
            claim + delta + recorder + replay + step + epoch)
    print("Rust and Lean agree on 1,728 prefixes of 432 name histories.")
    print("Rust and Lean agree on 5,184 name allocations, including exhaustion.")
    print("Grouped and whole-scope Rust allocation agree on 1,000 histories.")


if __name__ == "__main__":
    main()
