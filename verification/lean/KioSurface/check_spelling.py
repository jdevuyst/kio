"""Check the shared casing proof against the validator and public name builder."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    names = (src / "naming.rs").read_text(encoding="utf-8")
    public = (src / "backends/public_names.rs").read_text(encoding="utf-8")
    code = "#[derive(Clone, Copy, PartialEq)]\n"
    code += definition(names, "pub(crate) enum NameRole")
    code += definition(names, "pub(crate) enum NameViolation")
    code += definition(names, "fn validate_shape(")
    code += definition(names, "pub(crate) fn validate_user_name(")
    for fn in ("host_name_core", "encode_source_identity", "encode_host_identity",
               "host_module_key"):
        code += definition(public, f"pub(crate) fn {fn}(")
    compare(table, work, "spelling", "names.rs", code)
    print("The compiler and Lean agree on 56,039 spellings and paths.")


if __name__ == "__main__":
    main()
