from __future__ import annotations

from dataclasses import dataclass
from typing import TYPE_CHECKING, Literal, TypeVar, TypedDict, Union

from rich_typed_host import (
    create_rich_typed_host,
    CrateStorage,
    ApplyPolyFSource as PolySource,
    PackGetResultNextArgumentSource as OpenSource,
    kio_lift_stage,
)

if TYPE_CHECKING:
    from rich_typed_host import (
        KioApply1,
        KioFn,
        CrateConstructor,
        ApplyPolyF as Poly,
        PackGetResultNextArgument as Open,
        Box,
        Shadow,
        Functor,
        BoxConstructor,
        ShadowMkArgument1,
        RichTypedHostHost,
    )


T = TypeVar("T")
F = TypeVar("F")


stage_events: list[str] = []


class Identity(PolySource):
    def advance(self) -> KioFn[T, T]:  # pyright: ignore[reportInvalidTypeVarUse]
        stage_events.append("identity-stage")

        def identity(value: T) -> T:
            stage_events.append("identity-value")
            return value

        return identity


class OpenString(OpenSource[str]):
    def advance(self) -> KioFn[T, str]:  # pyright: ignore[reportInvalidTypeVarUse]
        stage_events.append("opener-stage")

        def open_value(_value: T) -> str:
            stage_events.append("opener-value")
            return "opened"

        return open_value


if TYPE_CHECKING:
    BoxString = Box[str, str]
    BoxFunctor = Functor[
        str, BoxConstructor[str]
    ]
    ShadowBoxString = Shadow[str, BoxString]


class ApiHost:
    def apply_poly(self, f: Poly) -> str:
        selected: KioFn[str, str] = f.advance()
        return selected("rank-N")

    def round_shadow(
        self, value: ShadowBoxString
    ) -> ShadowBoxString:
        return value

    def round_hkt(self, value: KioApply1[F, str]) -> KioApply1[F, str]:
        return value

    def round_functor(self, value: BoxFunctor) -> BoxFunctor:
        return value


class Host:
    def __init__(self) -> None:
        self.api = ApiHost()

    def string_to_kio(self, value: str) -> str:
        return value

    def string_from_kio(self, value: str) -> str:
        return value


host: RichTypedHostHost[str] = Host()
pkg = create_rich_typed_host(host)

assert pkg.api.poly() == "rank-N"

boxed = pkg.api.Box.mk("hkt")
hkt_boxed = pkg.api.hkt(boxed)
assert pkg.api.Box.get(hkt_boxed) == "hkt"
box_functor = pkg.api.functor(pkg.api.box_functor(boxed))
applied_box: KioApply1[
    BoxConstructor[str], str
] = pkg.api.Functor.get(box_functor)
assert pkg.api.Box.get(applied_box) == "hkt"
reconstructed_functor: BoxFunctor = pkg.api.Functor.mk(applied_box)
assert pkg.api.Box.get(
    pkg.api.Functor.get(pkg.api.functor(reconstructed_functor))
) == "hkt"
shadow_input: ShadowMkArgument1[
    BoxString
] = {"left": boxed, "right": kio_lift_stage(Identity())}
shadow = pkg.api.Shadow.mk(shadow_input)
shadow_payload = pkg.api.Shadow.get(pkg.api.shadow(shadow))
assert pkg.api.Box.get(shadow_payload["left"]) == "hkt"
assert stage_events == []
selected_int: KioFn[int, int] = shadow_payload["right"].advance()
assert stage_events == ["identity-stage"]
assert selected_int(37) == 37
selected_text: KioFn[str, str] = shadow_payload["right"].advance()
assert selected_text("selected") == "selected"
assert stage_events == [
    "identity-stage", "identity-value", "identity-stage", "identity-value"
]

packed = pkg.api.pack({"witness": "existential"})
open_string: KioFn[Open[str], str] = pkg.api.Pack.get(packed).advance()
hidden = open_string(kio_lift_stage(OpenString()))
assert hidden == "opened"
assert stage_events[-2:] == ["opener-stage", "opener-value"]

recursive_base = pkg.api.Recursive.mk({"tag": "left", "value": None})
recursive = pkg.api.Recursive.mk({"tag": "right", "value": recursive_base})
recursive_view = pkg.api.Recursive.get(recursive)
assert recursive_view["tag"] == "right"
assert pkg.api.Recursive.get(recursive_view["value"]) == {"tag": "left", "value": None}

deep_recursive = recursive_base
for _ in range(1200):
    deep_recursive = pkg.api.Recursive.mk(
        {"tag": "right", "value": deep_recursive}
    )
for _ in range(1200):
    deep_view = pkg.api.Recursive.get(deep_recursive)
    assert deep_view["tag"] == "right"
    deep_recursive = deep_view["value"]
assert pkg.api.Recursive.get(deep_recursive) == {
    "tag": "left", "value": None
}

stage_count = len(stage_events)
assert selected_int(41) == 41
assert stage_events[stage_count:] == ["identity-value"]
for index in range(4000):
    event_count = len(stage_events)
    selected_again: KioFn[int, int] = shadow_payload["right"].advance()
    assert stage_events[event_count:] == ["identity-stage"]
    assert selected_again(index) == index
    assert stage_events[event_count:] == ["identity-stage", "identity-value"]


class Tail(TypedDict):
    left: str
    right: str

class Triple(TypedDict):
    left: str
    right: Tail


class Arm0(TypedDict):
    tag: Literal["left"]
    value: str


class Arm1(TypedDict):
    tag: Literal["right"]
    value: str


class Arm2(TypedDict):
    tag: Literal["right"]
    value: Union[Arm0, Arm1]


SumPayload = Union[Arm0, Arm2]


@dataclass(frozen=True)
class ProductStorage:
    value: Triple


@dataclass(frozen=True)
class SumStorage:
    value: SumPayload


events: list[str] = []
payload: Triple = {"left": "head", "right": {"left": "middle", "right": "tail"}}


def pack_product(value: Triple) -> KioApply1[CrateConstructor, Triple]:
    assert value == payload
    events.append("pack-product")
    return CrateStorage[Triple].from_native(ProductStorage(value))


def read_product(value: KioApply1[CrateConstructor, Triple]) -> Triple:
    stored = CrateStorage[Triple].to_native(value)
    assert isinstance(stored, ProductStorage)
    assert stored.value == payload
    events.append("read-product")
    return stored.value


product_result: Triple = pkg.api.concrete_product_roundtrip(pack_product, read_product, payload)
assert product_result == payload
assert events == ["pack-product", "read-product"]

sum_payloads: tuple[SumPayload, ...] = (
    {"tag": "left", "value": "first"},
    {"tag": "right", "value": {"tag": "left", "value": "middle"}},
    {"tag": "right", "value": {"tag": "right", "value": "last"}},
)
for index, sum_payload in enumerate(sum_payloads):
    def pack_sum(value: SumPayload) -> KioApply1[CrateConstructor, SumPayload]:
        assert value == sum_payload
        events.append(f"pack-sum-{index}")
        return CrateStorage[SumPayload].from_native(SumStorage(value))

    def read_sum(value: KioApply1[CrateConstructor, SumPayload]) -> SumPayload:
        stored = CrateStorage[SumPayload].to_native(value)
        assert isinstance(stored, SumStorage)
        assert stored.value == sum_payload
        events.append(f"read-sum-{index}")
        return stored.value

    sum_result: SumPayload = pkg.api.concrete_sum_roundtrip(pack_sum, read_sum, sum_payload)
    assert sum_result == sum_payload

assert events == [
    "pack-product", "read-product",
    "pack-sum-0", "read-sum-0",
    "pack-sum-1", "read-sum-1",
    "pack-sum-2", "read-sum-2",
]

print("rich typed host ok")
