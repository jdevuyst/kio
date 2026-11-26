# A Python host reading the emitted typed stub at its true runtime shape.
# `create_...` returns the branded handle. `Pair` crosses as the exact
# TypedDict `{ "left": Name, "right": Count }`; the three-arm `Choice`
# crosses as nested discriminated `tag`/`value` unions carrying sealed
# Left, Middle, and Right values. The host constructs every shape through
# the public newtype methods and narrows every sum arm. If the `.pyi` loses that precision,
# strict Pyright rejects this independently-authored consumer.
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

    # A host-backed export: the package calls back into `api.print`.
    pkg.api.main.greet("hello from kio\n")
    labels = pkg.api.labels

    # Product values are precisely typed in both directions.
    pair = pkg.api.main.make("kio", 3)
    name: str = labels.Name.get(pair["left"])
    count: int = labels.Count.get(pair["right"])
    echoed_pair = pkg.api.main.echo_pair({
        "left": labels.Name.mk("host"),
        "right": labels.Count.mk(7),
    })
    echoed_name: str = labels.Name.get(echoed_pair["left"])
    echoed_count: int = labels.Count.get(echoed_pair["right"])

    # Each Choice arm is built with exact nested tagged dictionaries.
    # Literal tags narrow the emitted TypedDict union, and the
    # final NoReturn assertion proves that all three arms were handled.
    choices = (
        pkg.api.main.echo_choice({
            "tag": "left", "value": labels.Left.mk(11),
        }),
        pkg.api.main.echo_choice({
            "tag": "right", "value": {
                "tag": "left", "value": labels.Middle.mk("middle"),
            },
        }),
        pkg.api.main.echo_choice({
            "tag": "right", "value": {
                "tag": "right", "value": labels.Right.mk(29),
            },
        }),
    )
    rendered: list[str] = []
    for choice in choices:
        if choice["tag"] == "left":
            left: int = labels.Left.get(choice["value"])
            rendered.append(f"left:{left}")
            continue
        inner = choice["value"]
        if inner["tag"] == "left":
            middle: str = labels.Middle.get(inner["value"])
            rendered.append(f"middle:{middle}")
            continue
        if inner["tag"] == "right":
            right: int = labels.Right.get(inner["value"])
            rendered.append(f"right:{right}")
            continue
        assert_never(inner)

    # A nominal type namespace: constructor / projector. The
    # internal rep is opaque (`object`); the payload is its role type.
    wrapped = labels.Name.mk(name)
    unwrapped: str = labels.Name.get(wrapped)

    reserved: None = pkg.api.main.return_()

    _ = (count, echoed_name, echoed_count, rendered, unwrapped, reserved)


check(Host())
