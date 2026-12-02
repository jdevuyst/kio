"""Render standard __comptime__ calls for each two-goal model example."""

import sys
from pathlib import Path

from check_macros import ARROW, UNIT, check


WHOLE = f"__type_product__(ct, {UNIT}, {ARROW})"
BOTH = f"__type_product__(ct, {ARROW}, {ARROW})"
IDENTITY = ".(x) { x }"
ANNOTATED = ".(x: .) -> . { x }"
INVOKE_LEFT = "__term_call__(ct, __term_type__(ct, left), left, __term_unit__(ct))"
INVOKE_RIGHT = "__term_call__(ct, __term_type__(ct, right), right, __term_unit__(ct))"
FIX_RIGHT = ("b", ARROW)
ALIAS = ("a", "b")
SPLIT = ("whole", WHOLE)
PRODUCT = "__type_product__(ct, a, b)"


def product_child(side):
    projection = "__fst__" if side == "left" else "__snd__"
    return (
        "pure fn child(ct: __Comptime__, shape: __Type__) -> __Type__ {\n"
        "  __either__(__type_view__(ct, shape), .(_unit) { __type_unit__(ct) }, .(tail) {\n"
        "    __either__(tail, .(_bottom) { __type_unit__(ct) }, .(tail) {\n"
        f"      __either__(tail, .(fields) {{ {projection}(fields) }}, "
        ".(_other) { __type_unit__(ct) })\n    })\n  })\n}\n"
    )


def inputs(relations, *, observe=None, left=IDENTITY, right=IDENTITY,
           result="(. -> .) & (. -> .)", right_header=False, child=None):
    context = "fills"
    statements = []
    for i, (dst, arg) in enumerate(relations):
        name = f"f{i}"
        operation = (f"__fill_result__(ct, {context}, {arg})" if dst == "whole"
                     else f"__fill__(ct, {context}, {dst}, {arg})")
        statements.append(f"let {name} = {operation};")
        context = name
    if child:
        observe = f"child(ct, {PRODUCT})"
    if observe:
        statements.append(f"let _view = __type_view__(ct, {observe});")
    statements.append(f"(__intrinsic_pair__(ct, {INVOKE_LEFT}, {INVOKE_RIGHT}), {context})")
    right_cb = (f".(_u: .) -> (. -> .) {{ {right} }}" if right_header else f".{{ {right} }}")
    call = "combine[.][_]" if child else "combine"
    return (
        "mod api;\nimport __comptime__;\nimport __intrinsics__;\n"
        + (product_child(child) if child else "")
        + "pure fn build(ct: __Comptime__, fills: __Fill_ctx__, a: __Type__, b: __Type__, "
        "left: __Checked_term__, right: __Checked_term__) -> (__Checked_term__ & __Fill_ctx__) {\n"
        + "\n".join(statements)
        + "\n}\nmacro combine : [A][B] (. -> A) -> (. -> B) -> (A & B) { impl(fills) build }\n"
        + f"pub fn witness(action: . -> .) -> {result} {{ let result = "
        + f"{call}(.{{ {left} }})({right_cb}); result }}\n"
    )


different = {"left": "action()", "result": ". & (. -> .)"}
PROGRAMS = {
    "sibling": inputs([ALIAS, FIX_RIGHT]),
    "reverse-transcript": inputs([FIX_RIGHT, ALIAS]),
    "reverse-link": inputs([("b", "a"), ("a", ARROW)]),
    "whole": inputs([SPLIT], **different),
    "separate": inputs([("a", UNIT), FIX_RIGHT], **different),
    "known-head": inputs([SPLIT], observe=PRODUCT, **different),
    "unknown-child": inputs([SPLIT], observe="b", **different),
    "left-child": inputs([SPLIT], child="left", **different),
    "right-child": inputs([SPLIT], child="right", **different),
    "unanchored": inputs([ALIAS]),
    "slot-only": inputs([ALIAS], right=ANNOTATED),
    "observe-independent": inputs([ALIAS], right=ANNOTATED, observe="b"),
    "observe-linked": inputs([ALIAS], right=ANNOTATED, observe="a"),
    "unlinked": inputs([], right=ANNOTATED),
    "producer": inputs([("a", f"__term_type__(ct, {INVOKE_RIGHT})")], right=ANNOTATED),
    "outer-header": inputs([ALIAS], right_header=True),
    "conflict": inputs([SPLIT, ALIAS], left="()", result=". & (. -> .)"),
    "same-closed": inputs([("whole", BOTH), ALIAS]),
}


TYPE_ERRORS = {
    "unanchored": ("cannot infer type argument `A`",),
    "unlinked": ("cannot infer type argument `A`",),
    "conflict": ("type mismatch", "`. -> .`", "`.`"),
}


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2], Path(sys.argv[3]), "macro-pairs.tsv", PROGRAMS, TYPE_ERRORS)
