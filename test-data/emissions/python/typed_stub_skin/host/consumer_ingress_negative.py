# Causal input-precision contrast for consumer.py. Every malformed dict below
# would be accepted by a broad object parameter; the emitted Pair / Choice
# parameter types must reject each call independently under strict Pyright.
import sys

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


def check(host: BuildPythonTypedStubSkinHost[int, str]) -> None:
    pkg = create_build_python_typed_stub_skin(host)
    labels = pkg.api.labels

    pkg.api.main.echo_pair({"left": labels.Name.mk("missing Count")})
    pkg.api.main.echo_pair({"left": labels.Name.mk("wrong Count"), "right": "seven"})
    pkg.api.main.echo_choice({"tag": "unknown", "value": labels.Left.mk(1)})
    pkg.api.main.echo_choice({"tag": "right", "value": {"tag": "left", "value": 2}})


check(Host())
