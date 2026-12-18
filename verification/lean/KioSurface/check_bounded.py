"""Exercise the actual bounded leaf builder and both target adapters."""
from pathlib import Path
import sys

from compare_native import compare, definition


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src/backends"
    skin = (src / "skin.rs").read_text(encoding="utf-8")
    java = (src / "java/naming.rs").read_text(encoding="utf-8")
    owner = (src / "java/emit.rs").read_text(encoding="utf-8")
    hs = (src / "haskell/path_plan.rs").read_text(encoding="utf-8")
    limit = next(line for line in skin.splitlines()
                 if line.startswith("pub(crate) const NATIVE_ASCII_COMPONENT_MAX:"))
    code = "mod backends { pub mod skin {\n" + limit + "\n"
    for name in ["native_ascii_component_fits", "bounded_stem_ordinal"]:
        code += definition(skin, f"pub(crate) fn {name}(")
    code += "} }\nmod java {\n" + definition(java, "pub(super) fn class_name_fallback(") + "}\n"
    code += definition(owner, "fn java_owner_fallback(")
    code += hs[hs.index("const MODULE_FILE_SUFFIXES:"):hs.index("fn module_filename_overhead(")]
    code += definition(hs, "fn module_filename_overhead(") + definition(hs, "fn module_leaf_fits(")
    compare(table, work, "bounded", "leaves.rs", code)
    print("Rust and Lean agree on 5,016 bounded names. Checked compact Java names at width and machine boundaries.")


if __name__ == "__main__":
    main()
