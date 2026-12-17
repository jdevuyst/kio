"""Exercise bridge selection and newtype projections on distinct declarations."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    resolve = (src / "pass/resolve.rs").read_text(encoding="utf-8")
    code = definition(ast, "pub enum Visibility {")
    code += "impl Visibility {\n"
    code += method(ast, "pub fn is_exported(&self)")
    code += "}\n"
    code += definition(ast, "pub(crate) enum NewtypeHostSurface<'a, P: Phase> {")
    code += definition(ast, "impl<'a, P: Phase> NewtypeHostSurface<'a, P> {")
    code += "impl<P: Phase> Newtype<P> {\n"
    code += method(ast, "pub(crate) fn is_host_exported(&self)")
    code += method(ast, "pub(crate) fn host_surface(&self)")
    code += "}\n"
    code += definition(resolve, "pub fn bridged_module_paths<P: Phase>(")
    code += definition(resolve, "pub(crate) struct IndexedNewtypeHostSurface<'a, P: Phase> {")
    code += definition(resolve, "pub(crate) fn public_newtype_host_surfaces<P: Phase>(")
    code += definition(resolve, "pub(crate) fn glob_matches(")
    code += definition(resolve, "fn glob_matches_at(")
    compare(table, work, "nominal", "surface.rs", code)
    print("The bridge and newtype surface agree with Lean on 54 visibility combinations.")


if __name__ == "__main__":
    main()
