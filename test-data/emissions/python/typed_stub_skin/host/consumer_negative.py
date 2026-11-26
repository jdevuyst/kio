# Causal contrast for consumer.py: this strict consumer deliberately omits
# the Right arm. Against the emitted three-arm TypedDict union, the final
# assert_never call must fail with the remaining arm still inhabited.
import sys
from typing import NoReturn

from build_python_typed_stub_skin import (
    BuildPythonTypedStubSkinHost,
    create_build_python_typed_stub_skin,
)


class ApiCapabilities:
    def print(self, p0: str) -> None:
        sys.stdout.write(p0)


class Host:
    def __init__(self) -> None:
        self.api = ApiCapabilities()

    def i32_to_kio(self, value: int) -> int:
        return value

    def i32_from_kio(self, value: int) -> int:
        return value

    def string_to_kio(self, value: str) -> str:
        return value

    def string_from_kio(self, value: str) -> str:
        return value


def assert_never(value: NoReturn) -> NoReturn:
    raise AssertionError(f"unreachable value: {value!r}")


def check(host: BuildPythonTypedStubSkinHost[int, str]) -> None:
    pkg = create_build_python_typed_stub_skin(host)
    labels = pkg.api.labels
    choice = pkg.api.main.echo_choice({
        "tag": "right", "value": {"tag": "right", "value": labels.Right.mk(29)},
    })

    if choice["tag"] == "left":
        left: int = labels.Left.get(choice["value"])
        _ = left
        return
    inner = choice["value"]
    if inner["tag"] == "left":
        middle: str = labels.Middle.get(inner["value"])
        _ = middle
        return
    remaining_right: int = labels.Right.get(inner["value"])
    _ = remaining_right
    assert_never(inner)


check(Host())
