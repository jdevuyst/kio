from __future__ import annotations

from typing import TYPE_CHECKING
from app import create_app

if TYPE_CHECKING:
    from app import AppHost


class Api:
    def __init__(self, calls: list[str]) -> None:
        self.calls = calls

    def first(self) -> None:
        self.calls.append("first")

    def second(self) -> None:
        self.calls.append("second")


class Host:
    def __init__(self, calls: list[str]) -> None:
        self.api = Api(calls)


def check(host: AppHost, calls: list[str]) -> None:
    api = create_app(host).api
    api.return___()
    assert calls == ["first"], calls
    api.return__()
    assert calls == ["first", "second"], calls


log: list[str] = []
check(Host(log), log)
