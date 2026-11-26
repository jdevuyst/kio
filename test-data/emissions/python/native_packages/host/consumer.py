from __future__ import annotations

from typing import TYPE_CHECKING, Literal, TypedDict
import stages_first as first
import stages_second as second

if TYPE_CHECKING:
    from stages_first import KioFn, KioApply1, BoxConstructor as BoxMarker


class Host:
    def __init__(self) -> None:
        self.api = self
        self.calls = 0

    def mark(self) -> None:
        self.calls += 1


left_host = Host()
right_host = Host()
left = first.create_stages_first(left_host)
right = second.create_stages_second(right_host)

forward: second.PolyResult = left.api.poly()
reverse: first.PolyResult = right.api.poly()
assert left_host.calls == right_host.calls == 0
integers: second.KioFn[int, int] = forward.advance()
texts: first.KioFn[str, str] = reverse.advance()
assert left_host.calls == right_host.calls == 1
assert integers(37) == 37
assert texts("selected") == "selected"

nested: second.NestedResult = left.api.nested()
outer: first.NestedResultNext[int, int] = nested.advance()
assert left_host.calls == 2
inner: second.KioFn[int, first.KioFn[str, int]] = outer.advance()
assert left_host.calls == 3
assert inner(41)("unused") == 41

captured = left.api.captured(17, "retained")


class UnitInt(TypedDict):
    left: None
    right: int


captured_call: KioFn[UnitInt, str] = captured.advance()
assert captured_call({"left": None, "right": 17}) == "retained"

application: second.AppliedResult[BoxMarker] = right.api.applied()
applied: KioFn[KioApply1[BoxMarker, int], KioApply1[BoxMarker, int]] = application.advance()
boxed = first.BoxStorage[int].from_native(73)
roundtrip = applied(left.api.box_id(boxed))
assert first.BoxStorage[int].to_native(roundtrip) == 73
assert left_host.calls == 3
assert right_host.calls == 1


class NumberArm(TypedDict):
    tag: Literal["left"]
    value: int


class EmptyArm(TypedDict):
    tag: Literal["right"]
    value: None


choice: second.ChoiceResult = left.api.choice()
select: first.KioFn[NumberArm | EmptyArm, NumberArm | EmptyArm] = choice.advance()
assert select({"tag": "left", "value": 41}) == {"tag": "left", "value": 41}
reverse_choice: first.ChoiceResult = right.api.choice()
select_back: second.KioFn[NumberArm | EmptyArm, NumberArm | EmptyArm] = reverse_choice.advance()
assert select_back({"tag": "right", "value": None}) == {"tag": "right", "value": None}
print("shared stages ok")
