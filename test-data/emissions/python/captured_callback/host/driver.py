from probe import create

trace: list[str] = []


class Host:
    def __init__(self, name: str) -> None:
        self.api = self
        self.name = name

    def touch(self) -> None:
        trace.append(self.name)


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
print("".join(trace))
