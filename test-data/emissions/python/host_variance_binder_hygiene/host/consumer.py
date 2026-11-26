from app import create_app

class Token:
    pass
value = Token()
seen: list[str] = []
class Flat:
    def put(self, item: Token) -> None:
        assert item is value
        seen.append("put")
class Get:
    def get(self) -> Token:
        seen.append("get")
        return value
class A:
    b = Get()
class Host:
    a_b = Flat()
    a = A()
package = create_app(Host())
package.a_b.run(value)
assert package.a.b.run() is value
assert seen == ["put", "get"]
print("variance paths ok")
