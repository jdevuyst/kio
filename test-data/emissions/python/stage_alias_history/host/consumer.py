from typing import TypeVar

from stage_history import (
    ApplyCallback,
    ApplyCallbackSource,
    ApplyCallbackSource_,
    ApplyCallback_,
    KioFn,
    create_stage_history,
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
    def apply(self, callback: ApplyCallback, /) -> None:
        selected: KioFn[int, int] = callback.advance()
        assert selected(42) == 42


class Host:
    api = Api()


old: ApplyCallback = kio_lift_stage(Identity())
sink = Ignore()
new: ApplyCallback_ = kio_lift_stage(sink)
for_str: KioFn[str, str] = old.advance()
for_int: KioFn[int, None] = new.advance()
assert for_str("text") == "text"
for_int(42)
assert sink.calls == [42]
create_stage_history(Host()).api.call()
print("sealed callback names ok")
