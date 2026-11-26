from __future__ import annotations

from typing import TYPE_CHECKING, TypeVar
from none import KioFn, None__, NoneSource, True_, create_none, kio_lift_stage

if TYPE_CHECKING:
    from none import None_

T = TypeVar("T")


class Identity(NoneSource):
    def advance(self) -> KioFn[T, T]:
        return lambda value: value


package: None_ = create_none()
original: None__ = kio_lift_stage(Identity())
value: True_ = package.api.True_.mk()
at_true: KioFn[True_, True_] = package.api.same(original).advance()
assert at_true(value) is value
print("keyword types ok")
