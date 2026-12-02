from app import create

calls: list[str] = []
class UserHost:
    def echo(self) -> None:
        calls.append("same")
class ApiHost:
    users = UserHost()
class Host:
    api = ApiHost()
package = create(Host())
package.api.users.run()
assert calls == ["same"]
print("same ok")
