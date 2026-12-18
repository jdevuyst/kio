"""Run the production argument classifier on Lean's call shapes."""
from pathlib import Path
import sys

from compare_native import compare, definition, method


def rules(source):
    return "".join(definition(source, tag) for tag in (
        "fn call_callee(", "fn call_args(", "fn single_segment_callee(",
        "fn intrinsic_arity(", "struct IntrinsicCall<'a>", "fn classify_intrinsic<'a>(",
        "fn intrinsic_pair_components(", "fn value_arg(",
        "fn as_unary_fn(", "fn either_chain_args<'a>(",
        "fn handler_is_immediate_value(", "fn immediate_either_continuation(",
    ))


def main():
    table, work = map(Path, sys.argv[1:])
    here = Path(__file__).resolve().parent
    src = here.parents[2] / "kio-rs/src/pass/structural_recovery.rs"
    source = src.read_text(encoding="utf-8")
    ast = (src.parents[1] / "ast.rs").read_text(encoding="utf-8")
    code = rules(source) + "impl<P> Signature<P> {\n"
    code += method(ast, "pub fn value_params(") + method(ast, "pub fn value_param_names(") + "}\n"
    code += definition(source, "struct EitherTailCaptureScan<'expr, 'cache>")
    scan = definition(source, "impl<'expr> EitherTailCaptureScan<")
    # All remaining cases are inert literals or uninhabited in Prime.
    code += scan[:scan.index("            Expr::Unit {")] + "Expr::Other(_) => {} } } }\n"
    code += "impl Query {\n" + method(source, "fn either_tail_is_captured(") + "}\n"
    compare(table, work, "recovery", "classifier.rs", code)


if __name__ == "__main__":
    main()
