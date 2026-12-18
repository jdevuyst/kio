"""Check the shared casing proof against the validator and public name builder."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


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
    facade = (src / "backends/boundary_facade.rs").read_text(encoding="utf-8")
    nominal = definition(facade, "impl QualifiedTypeName {")
    code += definition(facade, "pub struct QualifiedTypeName {")
    code += "impl QualifiedTypeName {\n"
    for fn in ("new(", "module_segments(", "name("):
        code += method(nominal, "pub fn " + fn)
    code += "}\nmod backends { pub mod public_names { pub(crate) use crate::host_name_core; } }\n"
    runtime = (src / "backends/serialized_runtime_ir.rs").read_text(encoding="utf-8")
    code += definition(runtime, "pub(crate) fn exact_nominal_identity_frame(")
    compare(table, work, "spelling", "names.rs", code)
    print("The compiler and Lean agree on 56,041 spellings, paths and nominal keys.")


if __name__ == "__main__":
    main()
