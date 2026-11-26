from app import create_app

class First:
    def first(self) -> None:
        pass
class Second:
    def second(self) -> None:
        pass
class U:
    b = Second()
class A:
    u = U()
class AUnderscore:
    b = First()
class Host:
    a = A()
    a_ = AUnderscore()
create_app(Host())
print("host only paths ok")
