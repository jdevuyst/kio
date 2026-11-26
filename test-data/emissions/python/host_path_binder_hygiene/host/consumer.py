from app import create_app

seen: list[str] = []
class Token:
    pass
value = Token()
class Flat:
    def put(self, item: Token) -> None:
        assert item is value
        seen.append("put")
class First:
    def first(self) -> None:
        seen.append("first")
class Second:
    def second(self) -> None:
        seen.append("second")
class Get:
    def get(self) -> Token:
        seen.append("get")
        return value
class U:
    b = Second()
class A:
    b = Get()
    u = U()
class AUnderscore:
    b = First()
class Host:
    a_b = Flat()
    a = A()
    a_ = AUnderscore()
package = create_app(Host())
package.a_b.run(value)
assert package.a.b.run() is value
package.a_.b.run()
package.a.u.b.run()
assert seen == ["put", "get", "first", "second"]
print("host paths ok")
