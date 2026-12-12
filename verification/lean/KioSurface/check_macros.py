"""Compare fixed, user-written macro implementations with the Lean elaborator."""

import re
import subprocess
import sys
from pathlib import Path


UNIT = "__type_unit__(ct)"
ARROW = f"__type_arrow__(ct, {UNIT}, {UNIT})"
PAIR = f"__type_product__(ct, {UNIT}, {UNIT})"
OBSERVE = "let _view = __type_view__(ct, target);"
INVOKE = "__term_call__(ct, __term_type__(ct, callback), callback, __term_unit__(ct))"
UNIT_TERM = "__term_unit__(ct)"
PAIR_TERM = f"__intrinsic_pair__(ct, {UNIT_TERM}, {UNIT_TERM})"
SELECT_BY_VIEW = (
    f"__either__(__type_view__(ct, target), .(_u: .) {{ {UNIT_TERM} }}, "
    f".(_other) {{ {INVOKE} }})"
)


def declarations(relations=(), recipe=INVOKE, observe=False):
    """Render a module with a marked macro declaration and its implementation."""
    statements = []
    context = "fills"
    for index, candidate in enumerate(relations):
        successor = f"fills{index}"
        statements.append(f"let {successor} = __fill_result__(ct, {context}, {candidate});")
        context = successor
    if observe:
        statements.append(OBSERVE)
    statements.append(f"({recipe}, {context})")
    return declaration_with_body("\n".join(statements))


def declaration_with_body(body):
    return (
        "mod api;\nimport __comptime__;\nimport __intrinsics__;\n"
        "pure fn expand(ct: __Comptime__, fills: __Fill_ctx__, target: __Type__, "
        "callback: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {\n"
        + body
        + "\n}\nmacro choose : [T] (. -> T) -> T { impl(fills) expand }\n"
    )


def source(relations=(), callback="()", recipe=INVOKE, result=".", *,
           observe=False, call="choose", direct=False, implementation=None):
    application = f"{call}(.{{ {callback} }})"
    expression = application if direct else f"let result = {application}; result"
    declaration = (declarations(relations, recipe, observe) if implementation is None
                   else declaration_with_body(implementation))
    return (declaration +
            f"pub fn witness(action: . -> .) -> {result} {{ {expression} }}\n")


# These implementations exercise the actual reflection primitives. The model
# supplies the verdict and the right-hand term for the residual comparison.
PROGRAMS = {
    "anchored-identity": lambda body: source(callback=".(x) { x }", result="(. -> .)", implementation=body),
    "discarded-identity-fill": lambda body: source(callback=".(x) { x }", result="(. -> .)", implementation=body),
    "unanchored-identity": source([], ".(x) { x }", result="(. -> .)"),
    "strict-observation": lambda body: source(callback=".(x) { x }", result="(. -> .)", implementation=body),
    "synthesized-observation": lambda body: source(implementation=body),
    "known-observation": lambda body: source(call="choose[.]", implementation=body),
    "context-observation": source(observe=True, direct=True),
    "unit-selects-constant": source([], "action()", SELECT_BY_VIEW, call="choose[.]"),
    "arrow-selects-call": source([], ".(x) { x }", SELECT_BY_VIEW, "(. -> .)",
                                 call="choose[. -> .]"),
    "ignored-bad-callback": source([UNIT], ".(x) { x }", UNIT_TERM),
    "wrong-recipe": source([ARROW], ".(x) { x }", UNIT_TERM, "(. -> .)"),
    "self-then-ground": source(["target", UNIT], "action()"),
    "ground-then-self": source([UNIT, "target"], "action()"),
    "conflict-forward": source([UNIT, ARROW]),
    "conflict-reverse": source([ARROW, UNIT]),
    "synthesized": source(),
    "discard-callback": source([UNIT], "action()", UNIT_TERM),
    "build-pair": source([PAIR], "((), ())", PAIR_TERM, "(. & .)"),
}
PACKAGE = 'pkg probe;\nbuild { target kio-prime { out "out/prime/" } }\nbridge { api }\n'


TYPE_ERRORS = {
    "discarded-identity-fill": ("cannot infer type argument `T`",),
    "unanchored-identity": ("cannot infer type argument `T`",),
    "ignored-bad-callback": ("lambda expression", "function type was expected", "expected type is `.`"),
    "wrong-recipe": ("type mismatch", "`. -> .`", "`.`"),
    "conflict-forward": ("type mismatch", "`. -> .`", "`.`"),
    "conflict-reverse": ("type mismatch", "`. -> .`", "`.`"),
}


def run(args, cwd, expected=0, contains=None, diagnostic=()):
    completed = subprocess.run(args, cwd=cwd, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True)
    matched = not diagnostic or any(
        re.match(r"^.*:\d+:\d+: error\[[a-z][a-z0-9-]*\]: ", line)
        and all(fragment in line for fragment in diagnostic)
        for line in completed.stdout.splitlines())
    if completed.returncode != expected or (contains and contains not in completed.stdout) or not matched:
        raise SystemExit(f"{cwd.name}: {args} expected exit {expected}, evidence {contains!r}; "
                         f"diagnostic {diagnostic!r}; got {completed.returncode}\n{completed.stdout}")
    return completed.stdout


def check(full, prime, build, table, programs, type_errors, omitted_action=None):
    rows = (build / table).read_text().splitlines()
    if [row.split("\t")[0] for row in rows] != list(programs):
        raise SystemExit(f"{table}: macro correspondence sample lists differ")
    for row in rows:
        name, code, predicted, *implementation = row.split("\t")
        program = programs[name]
        if callable(program):
            [body] = implementation
            program = program(body)
        elif implementation:
            raise ValueError(f"{name}: unexpected implementation body")
        case = build / name
        case.mkdir()
        (case / "api.kio").write_text(program)
        (case / "probe.pkg.kio").write_text(PACKAGE)
        diagnostic = ()
        if code == "14":
            diagnostic = type_errors[name]
        elif code == "15":
            diagnostic = ("__type_view__", "inspected unresolved type information")
        run([full, "build", "kio-prime", "--no-cache"], case, int(code), diagnostic=diagnostic)
        if code != "0":
            continue
        emitted = case / "out" / "prime"
        run([prime, "check", "--no-cache"], emitted)
        module = emitted / "api.kio"
        materialized = module.read_text()
        # Equivalence claims are a surface testing form. Attach one only after
        # the standalone compiler has checked the original emitted Kio′.
        def compare(term):
            module.write_text(materialized +
                "\nequiv same_result(action: . -> .) { witness(action); " + term + " }\n")

        compare(predicted)
        run([full, "test", "--no-cache"], emitted, contains="1/1 equiv block passed")
        if name == omitted_action:
            compare("()")
            run([full, "test", "--no-cache"], emitted, 50, "fail equiv `same_result`")
    print(f"Surface macros: {len(rows)} verdicts; every accepted residual checked and compared.")


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2], Path(sys.argv[3]), "macro-examples.tsv",
          PROGRAMS, TYPE_ERRORS, omitted_action="self-then-ground")
