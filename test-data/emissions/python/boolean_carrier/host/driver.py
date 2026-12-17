from dataclasses import dataclass

from boolean_carrier import create


@dataclass(frozen=True, eq=False)
class Flag:
    truth: bool
    tag: str


class Api:
    def __init__(self):
        self.events = []
        self.left_value = Flag(False, "initial-left")
        self.right_value = Flag(False, "initial-right")

    def left(self):
        self.events.append("L")
        return self.left_value

    def callback(self, _unit):
        self.events.append("R")
        return self.right_value

    def factory(self):
        self.events.append("F")
        return self.callback

    def fallback(self):
        self.events.append("B")
        return lambda _unit: self.left()


class Host:
    def __init__(self):
        self.api = Api()

    def flag_to_kio(self, value):
        return value.truth

    def flag_from_kio(self, value):
        return Flag(value, "literal")


host = Host()
package = create(host)
for left_truth in [False, True]:
    for right_truth in [False, True]:
        left = Flag(left_truth, "left")
        right = Flag(right_truth, "right")
        host.api.left_value = left
        host.api.right_value = right
        host.api.events.clear()
        assert package.api.take_first() is right
        assert host.api.events == ["F", "B", "R"]

        host.api.events.clear()
        assert package.api.take_second() is left
        assert host.api.events == ["F", "B", "L"]

        for conjunction in [False, True]:
            taken = left_truth if conjunction else not left_truth
            expected = right if taken else left
            inline = package.api.and_inline if conjunction else package.api.or_inline
            opaque = package.api.and_callback if conjunction else package.api.or_callback
            factory = package.api.and_factory if conjunction else package.api.or_factory

            result = inline(left, right)
            assert result is expected
            assert result.tag == expected.tag

            host.api.events.clear()
            result = opaque(left, host.api.callback)
            assert result is expected
            assert result.tag == expected.tag
            assert host.api.events == (["R"] if taken else [])

            host.api.events.clear()
            result = factory()
            assert result is expected
            assert result.tag == expected.tag
            assert host.api.events == (["L", "F", "R"] if taken else ["L", "F"])
