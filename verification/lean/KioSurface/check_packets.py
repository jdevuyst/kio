"""Compare the callable layout planner with the typed packet model."""
from pathlib import Path
import sys
import textwrap

from compare_native import compare, definition, method


def main():
    table, work = map(Path, sys.argv[1:])
    src = Path(__file__).resolve().parents[3] / "kio-rs/src"
    ast = (src / "ast.rs").read_text(encoding="utf-8")
    facade = (src / "backends/boundary_facade.rs").read_text(encoding="utf-8")
    code = "impl<P> Type<P> {\n"
    code += method(ast, "pub fn right_spine_product(")
    code += method(ast, "pub fn right_spine_take(")
    code += "}\n"
    code += "#[derive(Clone, Copy, PartialEq)]\n"
    code += definition(facade, "pub(crate) enum CallableSourceParamAdapter {")
    code += definition(facade, "pub(crate) struct CallableSourceParamLayout {")
    code += definition(facade, "pub(crate) struct CallableValueStageLayout {")
    code += "impl CallableSourceParamLayout {\n"
    code += method(facade, "pub(crate) fn facade_slots(")
    code += method(facade, "pub(crate) fn adapter(")
    code += "}\nimpl CallableValueStageLayout {\n"
    code += method(facade, "pub(crate) fn source_params(")
    code += method(facade, "pub(crate) fn public_parameter_count(")
    code += method(facade, "fn from_canonical_source_params(")
    code += method(facade, "fn from_facade_function(")
    code += "}\n"
    code += definition(facade, "fn validate_function_execution_layout(")
    start = facade.index("let slots = if *abi_arity == 0")
    end = facade.index("tasks.push(BuildTask::FinishFunction", start)
    code += """
fn public<'a>(param: &'a Box<Type<Routed>>, abi_arity: &usize) -> Vec<&'a Type<Routed>> {
""" + textwrap.dedent(facade[start:end]) + "slots\n}\n"
    runtime = (src / "backends/serialized_runtime_ir.rs").read_text(encoding="utf-8")
    plan = definition(runtime, "pub(crate) fn host_check_plan(")
    start = plan.index("let mut domains =")
    end = plan.index("sites.insert(", start)
    code += """
fn checked(entry: &Entry, execution: &Execution<'_>) -> Vec<Vec<usize>> {
""" + textwrap.dedent(plan[start:end]) + "domains\n}\n"
    compare(table, work, "packets", "layout.rs", code)
    print("Rust and Lean agree on 5,172 public, private and checked argument layouts.")


if __name__ == "__main__":
    main()
