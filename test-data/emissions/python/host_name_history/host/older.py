from app import create_app

calls: list[str] = []

class UserHost:
    def echo(self) -> None:
        calls.append("first")

class ApiHost:
    users_: UserHost
    def __init__(self) -> None:
        self.users_ = UserHost()

class Host:
    def __init__(self) -> None:
        self._api = ApiHost()
        self.reads = 0

    @property
    def api(self) -> ApiHost:
        self.reads += 1
        return self._api

host = Host()
package = create_app(host)
other_host = Host()
other_package = create_app(other_host)
package.api.users.run()
class Replacement(UserHost):
    def echo(self) -> None:
        calls.append("second")
host.api.users_ = Replacement()
package.api.users.run()
other_package.api.users.run()
assert calls == ["first", "second", "first"]
assert host.reads == 4
assert other_host.reads == 2
print("older ok")
