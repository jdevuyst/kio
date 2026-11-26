from dataclasses import dataclass

from app import create_app


@dataclass
class ZetaFlag:
    truth: bool


@dataclass
class AlphaFlag:
    code: int


class Counter:
    def __init__(self) -> None:
        self.calls = 0

    def ping(self) -> None:
        self.calls += 1


class Host:
    def __init__(self) -> None:
        self.flag_to_kio = Counter()
        self.flag_from_kio_ = Counter()

    def flag_to_kio_(self, value: ZetaFlag, /) -> bool:
        return value.truth

    def flag_from_kio(self, value: bool, /) -> ZetaFlag:
        return ZetaFlag(value)

    def flag_to_kio__(self, value: AlphaFlag, /) -> bool:
        return value.code == 9

    def flag_from_kio__(self, value: bool, /) -> AlphaFlag:
        return AlphaFlag(9 if value else 3)


host = Host()
pkg = create_app(host)
assert pkg.zeta.clear(ZetaFlag(True)) == ZetaFlag(False)
assert pkg.alpha.clear(AlphaFlag(9)) == AlphaFlag(3)
pkg.flag_to_kio.call()
pkg.flag_from_kio.call()
assert (host.flag_to_kio.calls, host.flag_from_kio_.calls) == (1, 1)
print("directional adapters preserve both flags")
