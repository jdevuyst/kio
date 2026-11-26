from app import create_app


class Unused:
    def observe(self) -> None:
        raise AssertionError("unused provider was called")


class Host:
    unused = Unused()

    def i32_to_kio(self, value: int) -> int:
        return value

    def i32_from_kio(self, value: int) -> int:
        return value


api = create_app(Host()).api
api.users_.echo()
api.kid.run()
api.kid_()
assert api.Users.get(api.Users.mk(11)) == 11
assert api._Box.get(api._Box.mk(12)) == 12
assert api.FooBar.get(api.FooBar.mk(13)) == 13
assert api.Foo_.get(api.Foo_.mk(14)) == 14
assert api.True_.get(api.True_.mk(15)) == 15
assert api.True__.get(api.True__.mk(16)) == 16
print("python names ok")
