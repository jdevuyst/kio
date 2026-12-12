"""Check real surface lets and ordinary calls against their modeled residuals."""

import re
import sys
from pathlib import Path

from check_macros import ARROW, PACKAGE, UNIT, declarations, run


DECLARATIONS = """fn keep[T](a: T) -> T { a }
fn twice[T](a: T) -> T & T { (a, a) }
fn pick[T](a: T, _b: T) -> T { a }
pub host fn make[T]() -> T;
fn invoke[T](callback: . -> T) -> T { callback() }
pub host fn step(token: .) -> .;
"""
PROGRAMS = {
    "operand": "let y = keep(action()); y",
    "context": "keep(.(x) { x })",
    "let-boundary": "let f = keep(.(x) { x }); f",
    "typed-let": "let .(f: . -> .) = keep(.(x) { x }); f",
    "nested": "keep(keep(.(x) { x }))",
    "result-product": "twice(.(x) { x })",
    "output-conflict": "twice(())",
    "input-product": "let y = pick((action(), ())); y",
    "input-conflict": "let y = pick((action(), .(_u: .) -> . { () })); y",
    "written": "let f = keep[. -> .](.(x) { x }); f(action())",
    "result-only": "make()",
    "no-anchor": "let f = make(); f",
    "inferred-let": "let f = keep(action); f(())",
    "nested-chain": "keep(pick((action(), ())))",
    "macro-in-call": "let f = keep(choose(.{ .(x) { x } })); f",
    "call-in-macro": "let f = choose(.{ keep(.(x) { x }) }); f",
    "callback-let": "let f = choose(.{ let g = keep(.(x) { x }); g }); f",
    "callback-typed-let": "let f = choose(.{ let .(g: . -> .) = keep(.(x) { x }); g }); f",
    "missing-relation": "let f = keep(choose(.{ .(x) { x } })); f",
    "strict": "let f = keep(choose(.{ .(x) { x } })); f",
    "written-strict": "keep[. -> .](choose(.{ .(x) { x } }))",
    "product-strict": "twice(choose(.{ .(x) { x } }))",
    "whole-poly": "keep(choose(.{ .[A](x: A) { x } }))",
    "whole-poly-let": "let result = keep(choose(.{ .[A](x: A) { x } })); result",
    "ordinary-unknown": "let f = invoke(.{ keep(.(x) { x }) }); f",
    "ordinary-known": "invoke(.{ keep(.(x) { x }) })",
    "mixed-effect": "let y = choose(.{ keep(action(step(()))) }); y",
    "abstract-expected": ".[A] { .(x) { x } }",
    "abstract-written": "let f = .[A] -> A -> A { .(x) { x } }; f",
    "abstract-missing": "let f = .[A] { .(x) { x } }; f",
    "abstract-nested": ".[Outer] { .[Inner] { .(x) { x } } }",
    "abstract-kind": ".[*F] { () }",
    "abstract-annotation": ".[A] -> . -> . { .(x) { x } }",
    "abstract-incomplete": "let f = .[*F] { .[A] { () } }; ()",
    "abstract-scheme": ".[*F] { .[A] { .(x) { x } } }",
    "abstract-capture": "let f = .[Outer] { value }; f",
}
MACRO_HEADERS = {
    "macro-in-call": ([ARROW], False),
    "call-in-macro": ([ARROW], False),
    "callback-let": ([ARROW], False),
    "callback-typed-let": ([ARROW], False),
    "missing-relation": ([], False),
    "strict": ([ARROW], True),
    "written-strict": ([ARROW], True),
    "product-strict": ([ARROW], True),
    "whole-poly": ([], True),
    "whole-poly-let": ([], True),
    "mixed-effect": ([UNIT], False),
}
TYPE_ERRORS = {
    "callback-let": ("cannot infer type argument",),
    "ordinary-unknown": ("cannot infer type argument",),
    "missing-relation": ("cannot infer type argument",),
    "strict": ("__type_view__", "inspected unresolved type information"),
    "let-boundary": ("cannot infer type argument `T`",),
    "abstract-missing": ("cannot synthesize the type", "parameter `x`"),
    "abstract-kind": ("has kind", "matching expected forall parameter"),
    "abstract-incomplete": ("must bind a complete function scheme",),
    "abstract-annotation": ("type mismatch", "expected `.`", "found `. -> .`"),
    "no-anchor": ("cannot infer type argument `T`",),
    "output-conflict": ("type mismatch", "`. & (. -> .)`", "`. & .`"),
    "input-conflict": ("type mismatch", "`.`", "`. -> .`"),
}


RETURNED_STAGE = {
    "strict-mono": ". -> .",
    "strict-poly": "Poly",
}


def check_returned_stage(full, prime, build):
    rows = (build / "returned-stage.tsv").read_text().splitlines()
    if [row.split("\t")[0] for row in rows] != list(RETURNED_STAGE):
        raise SystemExit("returned stage correspondence sample lists differ")
    for row in rows:
        name, predicted = row.split("\t")
        written = RETURNED_STAGE[name]
        case = build / f"returned-stage-{name}"
        case.mkdir()
        (case / "probe.pkg.kio").write_text(PACKAGE)
        (case / "api.kio").write_text(declarations(observe=True) + """
pub type Poly = [A] A -> A;
fn poly[A](a: A) -> A { a }
fn supply() -> Poly { poly }
fn keep[T](a: T) -> T { a }
""" + f"pub fn witness() -> . -> . {{ keep[{written}](choose(.{{ supply() }})) }}\n")
        run([full, "build", "kio-prime", "--no-cache"], case)
        emitted = case / "out" / "prime"
        module = emitted / "api.kio"
        actual = module.read_text()
        witness = re.sub(r"\s+", "", actual.split("pub fn witness", 1)[1])
        if name == "strict-mono":
            # A wrapped argument list begins with a comma.
            operand = witness.partition("keep[.->.](")[2].removeprefix(",")
            if not operand.startswith(".(){") or "supply(())[.]" not in operand.partition("}")[0]:
                raise SystemExit(f"expected specialization inside the monomorphic operand: {actual}")
        else:
            if "keep[Poly](.(){supply(())}(()))[.]" not in witness:
                raise SystemExit(f"expected specialization after the completed value call: {actual}")
        with_prediction = actual + f"\nfn predicted() -> . -> . {{ {predicted} }}\n"
        module.write_text(with_prediction)
        run([prime, "check", "--no-cache"], emitted)
        module.write_text(with_prediction + "\nequiv same_result() { witness(); predicted() }\n")
        run([full, "test", "--no-cache"], emitted, contains="1/1 equiv block passed")
        if name == "strict-poly":
            # Keep the entire operand and move the returned-stage bracket
            # before its application. The same bracket is then ill-placed.
            premature, count = re.subn(
                r"(keep\[Poly\])\((\.\(\)\s*\{\s*supply\(\(\)\)\s*\}\(\(\)\))\)\[\.\]",
                r"\1[.](\2)", actual)
            if count != 1:
                raise SystemExit("expected one returned stage to move before its operand")
            (case / "premature.kio.txt").write_text(premature)
            module.write_text(premature)
            diagnostic = run([prime, "check", "--no-cache"], emitted, 14)
            (case / "premature.stderr").write_text(diagnostic)
        module.write_text(actual)
    print("Returned stage: both explicit placements matched; premature specialization rejected.")


def main(full, prime, build):
    rows = (build / "ordinary.tsv").read_text().splitlines()
    if [row.split("\t")[0] for row in rows] != list(PROGRAMS):
        raise SystemExit("ordinary correspondence sample lists differ")
    for row in rows:
        name, code, target, predicted = row.split("\t")
        case = build / f"ordinary-{name}"
        case.mkdir()
        (case / "probe.pkg.kio").write_text(PACKAGE)
        captures = name == "abstract-capture"
        parameters = "[Outer](action: . -> ., value: Outer)" if captures else "(action: . -> .)"
        arguments = "[Outer](action, value)" if captures else "(action)"
        signature = f"{parameters} -> {target}"
        prelude = "mod api;\n"
        if name in MACRO_HEADERS:
            relations, observe = MACRO_HEADERS[name]
            prelude = declarations(relations, observe=observe)
        (case / "api.kio").write_text(prelude + DECLARATIONS +
            f"pub fn witness{signature} {{ {PROGRAMS[name]} }}\n")
        run([full, "build", "kio-prime", "--no-cache"], case, int(code),
            diagnostic=TYPE_ERRORS[name] if code != "0" else ())
        if code != "0":
            continue
        emitted = case / "out" / "prime"
        run([prime, "check", "--no-cache"], emitted)
        module = emitted / "api.kio"
        actual = module.read_text()
        if name in {"typed-let", "call-in-macro", "macro-in-call"}:
            # Removing the inserted type application must invalidate standalone Kio′.
            mutated, count = re.subn(r"\bkeep\s*\[\s*\.\s*->\s*\.\s*\]", "keep", actual)
            if count != 1:
                raise SystemExit("expected one materialized keep[. -> .] call")
            module.write_text(mutated)
            run([prime, "check", "--no-cache"], emitted, 14)
        if captures:
            # Give the same term the inner binder as its promised result.
            # Both quantifiers have kind *, so kind checking alone cannot reject it.
            module.write_text(actual + "\nfn captured" + parameters + " -> [Inner] Inner { "
                              + predicted + " }\n")
            run([prime, "check", "--no-cache"], emitted, 14, diagnostic=("type mismatch",))
        claim = f"equiv same_result{parameters} {{ witness{arguments}; predicted{arguments} }}\n"
        def compare(body):
            module.write_text(actual + f"\nfn predicted{signature} {{ {body} }}\n" + claim)
        compare(predicted)
        run([full, "test", "--no-cache"], emitted, contains="1/1 equiv block passed")
        if name in {"operand", "mixed-effect"}:
            compare("()")
            run([full, "test", "--no-cache"], emitted, 50, "fail equiv `same_result`")
        if name == "mixed-effect":
            compare("step(action(()))")
            run([full, "test", "--no-cache"], emitted, 50, "fail equiv `same_result`")
    print(f"Call and let elaboration: {len(rows)} verdicts; every accepted residual checked and compared.")
    check_returned_stage(full, prime, build)


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2], Path(sys.argv[3]))
