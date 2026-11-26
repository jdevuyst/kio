from __future__ import annotations

import native_snake_names
from native_snake_names import create_native_snake_names


class Capabilities:
    def kio_lift(self, value: int) -> int:
        return value + 1


class Host:
    word_api = Capabilities()

    def number_to_kio(self, value: int) -> int:
        return value

    def number_from_kio(self, value: int) -> int:
        return value


assert not hasattr(native_snake_names, "kio_lift")
package = create_native_snake_names(Host())
assert package.word_api.round_trip(41) == 42
value = package.word_api.UserToken.mk(19)
assert package.word_api.UserToken.get(value) == 19
print("snake names ok")
