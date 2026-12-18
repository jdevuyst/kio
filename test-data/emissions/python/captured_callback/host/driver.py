from typing import Callable, TypeVar

from probe import create

A = TypeVar("A")

trace: list[str] = []


class Host:
    def __init__(self, name: str) -> None:
        self.api = self
        self.name = name

    def touch(self) -> None:
        trace.append(self.name)

    def decorate(self, callback: Callable[[A], A]) -> Callable[[A], A]:
        trace.append(self.name)

        def wrapped(value: A) -> A:
            trace.append("(")
            result = callback(value)
            trace.append(")")
            return result

        return wrapped


a = create(Host("A")).api
saved = a.capture()
b = create(Host("B")).api
b.deliver(saved)
a.deliver(b.capture())
b.deliver(saved)
chain = b.relay(saved)
c = create(Host("C")).api
c.deliver(chain)
a.deliver(chain)
b.deliver(c.relay(a.relay(chain)))
b.resume(saved)
print("".join(trace))
