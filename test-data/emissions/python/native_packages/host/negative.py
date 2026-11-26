import stages_first as first
import stages_second as second


def selected(poly: first.PolyResult) -> int:
    integers: second.KioFn[int, int] = poly.advance()
    return integers("wrong")


def nested(poly: first.NestedResult) -> int:
    outer: second.NestedResultNext[int, int] = poly.advance()
    inner: first.KioFn[int, second.KioFn[str, int]] = outer.advance()
    return inner(7)(False)


def swapped(value: first.CapturedResult[int, str]) -> first.CapturedResult[str, int]:
    return value


def foreign(value: first.Token) -> second.Token:
    return value


def wrong_application(value: second.AppliedResult[first.BoxConstructor]) -> second.AppliedResult[second.BoxConstructor]:
    return value


def regeneralize(value: first.KioFn[int, int]) -> second.KioFn[str, str]:
    return value


def identity(value: int) -> int:
    return value


def invalid_argument() -> int:
    integers: first.KioFn[int, int] = identity
    selected: second.KioFn[int, int] = integers
    return selected("wrong")
