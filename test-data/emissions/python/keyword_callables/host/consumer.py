from __future__ import annotations

from typing import TYPE_CHECKING, Callable, TypeVar

from keyword_callables import create_keyword_callables

if TYPE_CHECKING:
    from keyword_callables import KeywordCallablesHost

T = TypeVar("T")


class Capabilities:
    def from_(self, value: T) -> T:
        return value

    def from__(self, callback: Callable[[T], T]) -> Callable[[T], T]:
        return callback


class Host:
    def __init__(self) -> None:
        self.api = Capabilities()


def check(host: KeywordCallablesHost) -> None:
    api = create_keyword_callables(host).api
    number: int = api.return_(3)
    text: str = api.return_("word")
    callback: Callable[[int], int] = api.return___(lambda value: value + 2)
    assert (number, text, callback(3)) == (3, "word", 5)
    api.return__()
    api.async_()
    api._return()
    api.match()


check(Host())
