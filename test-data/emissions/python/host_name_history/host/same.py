from app import create_app

calls: list[str] = []
class UserHost:
    def echo(self) -> None:
        calls.append("same")
class ApiHost:
    users = UserHost()
class Host:
    api = ApiHost()
package = create_app(Host())
package.api.users.run()
assert calls == ["same"]
print("same ok")
