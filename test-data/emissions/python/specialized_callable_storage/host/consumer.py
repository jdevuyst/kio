from __future__ import annotations

from typing import TYPE_CHECKING, Any, Callable, TypeVar, cast

from callable_peer import create as create_callable_peer

from specialized_callable import (
    KioApply1,
    KioFn,
    BoxConstructor,
    BoxStorage,
    create as create_specialized_callable,
)

if TYPE_CHECKING:
    from specialized_callable import SpecializedCallableHost
    from specialized_callable import N as Nominal
    from callable_peer import CallablePeerHost
    from callable_peer import Hidden as PeerHidden

T = TypeVar("T")


class ApiHost:
    def __init__(self) -> None:
        self.packed = 0
        self.calls = 0

    def pack(self, value: T) -> KioApply1[BoxConstructor, T]:
        self.packed += 1
        return BoxStorage[T].from_native(value)

    def invoked(self) -> None:
        self.calls += 1


class Host:
    def __init__(self) -> None:
        self.api = ApiHost()

    def number_to_kio(self, value: int) -> int:
        return value

    def number_from_kio(self, value: int) -> int:
        return value


def unbox(value: KioApply1[BoxConstructor, T]) -> T:
    return cast(T, BoxStorage[T].to_native(value))


host = Host()
typed_host: SpecializedCallableHost[int] = host
pkg = create_specialized_callable(typed_host)
callbacks = [unbox(pkg.api.boxed()), unbox(pkg.api.boxed_named()), unbox(pkg.api.boxed_literal())]
assert host.api.packed == 3
assert host.api.calls == 0
valid = pkg.api.N.mk(17)
foreign = pkg.other.N.mk(29)
assert pkg.other.N.get(foreign) == 29
for count, callback in enumerate(callbacks, 1):
    assert pkg.api.N.get(callback(valid)) == 17
    assert host.api.calls == count
assert host.api.packed == 3

peer_host = Host()
typed_peer_host: CallablePeerHost[int] = peer_host
peer = create_callable_peer(typed_peer_host)
own_hidden = pkg.api.make_hidden(53)
peer_hidden = peer.api.make_hidden(67)
own_packed = pkg.api.make_packed(71)
peer_packed = peer.api.make_packed(89)
assert pkg.api.read_hidden(own_hidden) == 53
assert peer.api.read_hidden(peer_hidden) == 67
assert pkg.api.read_packed(own_packed) == 71
assert peer.api.read_packed(peer_packed) == 89
assert host.api.calls == 5
assert peer_host.api.calls == 2

for reader, wrong, selected, other in [
    (cast(Callable[[object], int], pkg.api.read_hidden), peer_hidden, host, peer_host),
    (cast(Callable[[object], int], peer.api.read_hidden), own_hidden, peer_host, host),
    (cast(Callable[[object], int], pkg.api.read_packed), peer_packed, host, peer_host),
    (cast(Callable[[object], int], peer.api.read_packed), own_packed, peer_host, host),
]:
    before_selected, before_other = selected.api.calls, other.api.calls
    try:
        reader(wrong)
    except TypeError:
        pass
    else:
        raise AssertionError("independent package opened a foreign nominal")
    # The Kio reader calls invoked before its private projector accesses storage.
    assert selected.api.calls == before_selected + 1
    assert other.api.calls == before_other

# Row and sum shells carry restricted values without exposing their payloads.
write_only = pkg.api.WriteOnly.mk(31)
read_only = pkg.api.make_read_only(47)
assert pkg.api.read_write_only(write_only) == 31
assert pkg.api.ReadOnly.get(read_only) == 47
assert not hasattr(pkg.api.WriteOnly, "get")
assert not hasattr(pkg.api.ReadOnly, "mk")
for value in (write_only, read_only):
    assert not hasattr(value, "payload")
    try:
        cast(Any, type(value))(31)
    except TypeError:
        pass
    else:
        raise AssertionError("ordinary initializer forged a nominal")
mixed = pkg.api.keep_mixed({"left": write_only, "right": read_only})
assert pkg.api.read_write_only(mixed["left"]) == 31
assert pkg.api.ReadOnly.get(mixed["right"]) == 47
for transported in (mixed["left"], mixed["right"]):
    assert not hasattr(transported, "payload") and not hasattr(transported, "value")
left_choice = pkg.api.keep_choice({"tag": "left", "value": write_only})
assert left_choice["tag"] == "left" and pkg.api.read_write_only(left_choice["value"]) == 31
assert not hasattr(left_choice["value"], "payload") and not hasattr(left_choice["value"], "value")
choice = pkg.api.keep_choice({"tag": "right", "value": read_only})
assert choice["tag"] == "right" and pkg.api.ReadOnly.get(choice["value"]) == 47
assert not hasattr(choice["value"], "payload") and not hasattr(choice["value"], "value")


depth_calls = [0, 0]


def foreign_transform(value: Nominal[int]) -> PeerHidden[int]:
    depth_calls[0] += 1
    assert pkg.api.N.get(value) == 17
    return peer_hidden


deep_callback: KioFn[Nominal[int], PeerHidden[int]] = foreign_transform
for _ in range(4000):
    deep_callback = pkg.api.relay_callback(deep_callback)
    deep_callback = peer.api.relay_callback(deep_callback)
assert depth_calls == [0, 0]
assert peer.api.read_hidden(deep_callback(valid)) == 67
assert depth_calls == [1, 0]


def foreign_factory(_unit: None) -> KioFn[Nominal[int], PeerHidden[int]]:
    depth_calls[1] += 1
    return foreign_transform


deep_factory: KioFn[None, KioFn[Nominal[int], PeerHidden[int]]] = foreign_factory
for _ in range(4000):
    deep_factory = pkg.api.relay_factory(deep_factory)
    deep_factory = peer.api.relay_factory(deep_factory)
assert depth_calls == [1, 0]
returned_callback = deep_factory(None)
assert depth_calls == [1, 1]
assert peer.api.read_hidden(returned_callback(valid)) == 67
assert depth_calls == [2, 1]
assert host.api.calls == 7
assert peer_host.api.calls == 6
print("specialized callable storage and privacy ok")
