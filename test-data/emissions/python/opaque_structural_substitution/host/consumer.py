from __future__ import annotations

from typing import TYPE_CHECKING, Generic, Literal, TypeAlias, TypeVar, TypedDict, cast

from opaque_substitution import (
    create_opaque_substitution,
    KioApply1,
    BoxConstructor,
    BoxStorage,
)

if TYPE_CHECKING:
    from opaque_substitution import (
        OpaqueSubstitutionHost,
        PutLeftResultTypeArgument1,
        PutRightResultTypeArgument1,
    )

T = TypeVar("T")
A = TypeVar("A")
B = TypeVar("B")


class Pair(TypedDict):
    left: int
    right: int


if TYPE_CHECKING:
    class Left(TypedDict, Generic[A]):
        tag: Literal["left"]
        value: A

    class Right(TypedDict, Generic[B]):
        tag: Literal["right"]
        value: B

    Sum: TypeAlias = Left[A] | Right[B]


class ApiHost:
    def __init__(self) -> None:
        self.unbox_calls = 0
        self.consumed: list[tuple[int, int]] = []
        self.packed = 0
        self.length_calls = 0

    def unbox(self, boxed: KioApply1[BoxConstructor, T]) -> T:
        self.unbox_calls += 1
        return cast(T, BoxStorage[T].to_native(boxed))

    def consume(self, head: int, tail: int) -> int:
        self.consumed.append((head, tail))
        return head

    def pack(self, value: T) -> KioApply1[BoxConstructor, T]:
        self.packed += 1
        return BoxStorage[T].from_native(value)

    def text_length(self, value: str) -> int:
        self.length_calls += 1
        return len(value)


class Host:
    def __init__(self) -> None:
        self.api = ApiHost()

    def number_to_kio(self, value: int) -> int:
        return value

    def number_from_kio(self, value: int) -> int:
        return value

    def text_to_kio(self, value: str) -> str:
        return value

    def text_from_kio(self, value: str) -> str:
        return value


host = Host()
typed_host: OpaqueSubstitutionHost[int, str] = host
pkg = create_opaque_substitution(typed_host)
direct: Pair = {"left": 173, "right": 409}
relayed: Pair = {"left": 291, "right": 617}
direct_box = BoxStorage[Pair].from_native(direct)
relayed_box = BoxStorage[Pair].from_native(relayed)
assert pkg.api.direct(direct_box) == 173
assert pkg.api.through_relay(relayed_box) == 291
assert host.api.unbox_calls == 2
assert host.api.consumed == [(173, 409), (291, 617)]

# Select the absent index through the exact producer type, then check the
# independently authored equivalent sum under invariant Box without conversion.
left_selected: KioApply1[BoxConstructor, PutLeftResultTypeArgument1[int, str]] = pkg.api.put_left(73)
right_selected: KioApply1[BoxConstructor, PutRightResultTypeArgument1[int, str]] = pkg.api.put_right("right")
left: KioApply1[BoxConstructor, Sum[int, str]] = left_selected
right: KioApply1[BoxConstructor, Sum[int, str]] = right_selected
assert host.api.packed == 2
assert pkg.api.read_sum(left) == 73
assert pkg.api.read_sum(right) == 5
assert host.api.unbox_calls == 4
assert host.api.length_calls == 1
assert host.api.consumed == [(173, 409), (291, 617)]
print("opaque structural substitution ok")
