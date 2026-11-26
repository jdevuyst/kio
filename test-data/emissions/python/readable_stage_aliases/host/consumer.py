from typing import TypeVar

from callback_probe import (
    Identity,
    IdentitySource,
    KioFn,
    BoxStorage,
    create_callback_probe,
    kio_lift_stage,
)

T = TypeVar("T")


class Callback(IdentitySource):
    def advance(self) -> KioFn[T, T]:  # pyright: ignore[reportInvalidTypeVarUse]
        def identity(value: T, /) -> T:
            return value

        return identity


package = create_callback_probe()
callback = kio_lift_stage(Callback())
same = package.api.echo(package.api.generic(callback))
boxed = BoxStorage[Identity].from_native(same)
returned = package.api.keep(boxed)
stored = BoxStorage[Identity].to_native(returned)
assert stored is same
for_int: KioFn[int, int] = same.advance()
for_str: KioFn[str, str] = same.advance()
assert for_int(42) == 42
assert for_str("text") == "text"
print("Python typed stage and opaque box transport ok")
