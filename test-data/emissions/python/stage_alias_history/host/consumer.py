from typing import TypeVar

from stage_history import (
    ApplyCallback,
    ApplyCallbackSource,
    ApplyCallbackSource_,
    ApplyCallback_,
    KioFn,
    RelayFirst,
    RelayFirstSource,
    SubmitSecond,
    create,
    kio_lift_stage,
)

T = TypeVar("T")


class Identity(ApplyCallbackSource):
    def advance(self) -> KioFn[T, T]:  # pyright: ignore[reportInvalidTypeVarUse]
        return lambda value: value


class Ignore(ApplyCallbackSource_):
    def __init__(self) -> None:
        self.calls: list[object] = []

    def advance(self) -> KioFn[T, None]:
        def record(value: T, /) -> None:
            self.calls.append(value)

        return record


class Api:
    def submit(self, first: SubmitSecond, /) -> None:
        selected: KioFn[int, int] = first.advance()
        assert selected(7) == 7

    def apply(self, callback: ApplyCallback, /) -> None:
        selected: KioFn[int, int] = callback.advance()
        assert selected(42) == 42


class Host:
    api = Api()


def relay(source: RelayFirstSource) -> RelayFirst:
    return create(Host()).api.relay(kio_lift_stage(source))


returned: KioFn[str, str] = relay(Identity()).advance()
assert returned("renamed") == "renamed"
old: ApplyCallback = kio_lift_stage(Identity())
sink = Ignore()
new: ApplyCallback_ = kio_lift_stage(sink)
for_str: KioFn[str, str] = old.advance()
for_int: KioFn[int, None] = new.advance()
assert for_str("text") == "text"
for_int(42)
assert sink.calls == [42]
create(Host()).api.call()
print("sealed callback names ok")
