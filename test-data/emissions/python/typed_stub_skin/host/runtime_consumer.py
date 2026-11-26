from __future__ import annotations

from typing import TYPE_CHECKING

from build_python_typed_stub_skin import create_build_python_typed_stub_skin

if TYPE_CHECKING:
    from build_python_typed_stub_skin import BuildPythonTypedStubSkinHost


class ApiCapabilities:
    def __init__(self) -> None:
        self.messages: list[str] = []

    def print(self, p0: str) -> None:
        self.messages.append(p0)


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


def check(host: BuildPythonTypedStubSkinHost[int, str], observed: Host) -> None:
    pkg = create_build_python_typed_stub_skin(host)
    pkg.api.main.greet("hello from kio\n")
    labels = pkg.api.labels
    pair = pkg.api.main.make("kio", 3)
    name: str = labels.Name.get(pair["left"])
    count: int = labels.Count.get(pair["right"])
    echoed = pkg.api.main.echo_pair({
        "left": labels.Name.mk("host"),
        "right": labels.Count.mk(7),
    })
    wrapped = labels.Name.mk(name)
    unwrapped: str = labels.Name.get(wrapped)
    choices = (
        pkg.api.main.echo_choice({"tag": "left", "value": labels.Left.mk(11)}),
        pkg.api.main.echo_choice({"tag": "right", "value": {
            "tag": "left", "value": labels.Middle.mk("middle"),
        }}),
        pkg.api.main.echo_choice({"tag": "right", "value": {
            "tag": "right", "value": labels.Right.mk(29),
        }}),
    )
    reserved: None = pkg.api.main.return_()

    assert count == 3
    assert labels.Name.get(echoed["left"]) == "host"
    assert labels.Count.get(echoed["right"]) == 7
    assert labels.Left.get(choices[0]["value"]) == 11
    assert labels.Middle.get(choices[1]["value"]["value"]) == "middle"
    assert labels.Right.get(choices[2]["value"]["value"]) == 29
    assert unwrapped == "kio"
    assert reserved is None
    assert observed.api.messages == ["hello from kio\n"]


runtime_host = Host()
check(runtime_host, runtime_host)
