"""Observe reflected types and specialization sites independently of the final type."""
import sys
from pathlib import Path

from check_macros import ARROW, INVOKE, PACKAGE, PAIR, UNIT, declarations, run


POLY = ("__type_forall__(ct, __type_arity_zero__(ct), .(v) { "
        "__type_arrow__(ct, __type_var__(ct, v), __type_var__(ct, v)) })")
UNARY = ". -> ."
DECLS = """
pub type Poly = [A] A -> A;
fn poly[A](a: A) -> A { a }
fn supply() -> Poly { poly }
fn keep[T](a: T) -> T { a }
"""
# Written outer argument, written macro argument, expected result.
CALLS = {
    "outer-mono": (UNARY, "", UNARY),
    "outer-poly": ("Poly", "", UNARY),
    "implicit": ("", "", UNARY),
    "whole": ("", "", "Poly"),
    "local-mono": ("", UNARY, UNARY),
    "local-poly": ("", "Poly", UNARY),
    "between": (UNARY, "Poly", UNARY),
    "nonunit": ("", "", "(. & .) -> (. & .)"),
}


TWO = """
pub type Poly = [A][B] A -> B -> A;
fn poly[A][B](a: A) -> B -> A { .(_b: B) { a } }
fn supply() -> Poly { poly }
fn keep[T](a: T) -> T { a }
"""
BOTH = ("__type_forall__(ct, __type_arity_zero__(ct), .(x) { "
        "__type_forall__(ct, __type_arity_zero__(ct), .(y) { "
        "__type_arrow__(ct, __type_var__(ct, x), "
        "__type_arrow__(ct, __type_var__(ct, y), __type_var__(ct, x))) }) })")
CLOSED = f"__type_arrow__(ct, {UNIT}, __type_arrow__(ct, {PAIR}, {UNIT}))"
TYPED = ". -> (. & .) -> ."
PAIRS = {
    "two-inside": (TYPED, "", TYPED),
    "two-middle": (TYPED, "Poly", TYPED),
    "two-outside": ("", "", TYPED),
    "two-complete": ("", "", "Poly"),
}


def program(outer, inner, result, view, body="supply()", definitions=DECLS):
    # The wrong observation deliberately returns Unit instead of a function.
    test = f"__type_equal__(ct, target, {view})"
    recipe = (f"__comptime_if_then_else__(ct)({test}, "
              f".() {{ {INVOKE} }}, .() {{ __term_unit__(ct) }})")
    keep = f"keep[{outer}]" if outer else "keep"
    choose = f"choose[{inner}]" if inner else "choose"
    expr = f"{keep}({choose}(.{{ {body} }}))"
    return declarations(recipe=recipe) + definitions + f"pub fn witness() -> {result} {{ {expr} }}\n"


def placement(module, stage, pair):
    term = "".join(module.split("pub fn witness", 1)[1].split())
    thunk = ".(){supply(())}(())"
    if pair:
        generic = f"keep[[A][B]A->B->A]({thunk})"
        term = term.replace("keep[Poly]", "keep[[A][B]A->B->A]")
        args = "[.][.&.]"
        if stage == "unchanged":
            return generic in term and generic + "[" not in term and args not in term
        if term.count(args) != 1:
            return False
        if stage == "after":
            return generic + args in term
        site = {"inside": "supply(())", "between": thunk}[stage]
        return "keep[.->(.&.)->.](" in term and site + args in term
    if stage == "inside":
        return "keep[.->.](" in term and "supply(())[.]" in term
    if stage == "between":
        return thunk + "[.]" in term and "keep[.->.](" in term
    generic = f"keep[[A]A->A]({thunk})"
    term = term.replace("keep[Poly]", "keep[[A]A->A]")
    if stage == "unchanged":
        return generic in term and generic + "[" not in term
    if stage.startswith("after "):
        arg = stage.removeprefix("after ").strip("()").replace(" ", "")
        return generic + f"[{arg}]" in term
    return False


def check(full, prime, build):
    rows = (build / "visible.tsv").read_text().splitlines()
    if [row.split("\t")[0] for row in rows] != [*CALLS, *PAIRS]:
        sys.exit("macro observation sample lists differ")
    for row in rows:
        name, observed, stage, prediction = row.split("\t")
        case = build / f"visible-{name}"
        case.mkdir()
        (case / "probe.pkg.kio").write_text(PACKAGE)
        pair = name in PAIRS
        args = PAIRS[name] if pair else CALLS[name]
        for probe, wanted in (("mono", CLOSED if pair else ARROW), ("poly", BOTH if pair else POLY)):
            (case / "api.kio").write_text(program(*args, wanted, definitions=TWO if pair else DECLS))
            command = [full, "build", "kio-prime", "--no-cache"]
            if probe != observed:
                run(command, case, 14, diagnostic=("type mismatch", "found `.`"))
                continue
            run(command, case)
            emitted = case / "out" / "prime"
            module = emitted / "api.kio"
            actual = module.read_text()
            if not placement(actual, stage, pair):
                sys.exit(f"{name}: expected {stage} in {actual}")
            predicted = actual + f"\nfn predicted() -> {args[2]} {{ {prediction} }}\n"
            module.write_text(predicted)
            run([prime, "check", "--no-cache"], emitted)
            module.write_text(predicted + "\nequiv result() { witness(); predicted() }\n")
            run([full, "test", "--no-cache"], emitted, contains="1/1 equiv block passed")
    # A bare lambda cannot supply T independently. The monomorphic final
    # expectation cannot make the strict read succeed here.
    case = build / "visible-unresolved"
    case.mkdir()
    (case / "probe.pkg.kio").write_text(PACKAGE)
    source = case / "api.kio"
    source.write_text(program("", "", UNARY, ARROW, ".(x) { x }"))
    run([full, "check", "--no-cache"], case, 15,
        diagnostic=("__type_equal__", "inspected unresolved type information"))
    source.write_text(program("Poly", UNARY, UNARY, ARROW))
    run([full, "check", "--no-cache"], case, 14, diagnostic=("type mismatch", "found `. -> .`"))
    source.write_text(program("", "", ". -> !", POLY))
    run([full, "check", "--no-cache"], case, 14, diagnostic=("type mismatch", "expected `. -> !`"))
    partial = "[B] . -> B -> ."
    for args in (("", "", partial), (partial, "", TYPED), (TYPED, partial, TYPED),
                 ("", "", ". -> (. & .) -> (. & .)")):
        source.write_text(program(*args, "target", definitions=TWO))
        run([full, "check", "--no-cache"], case, 14, diagnostic=("type mismatch",))
    print(f"Macro visibility matched {len(rows)} paired observations and seven rejections.")


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2], Path(sys.argv[3]))
