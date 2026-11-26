import stages_first as first


def selected(poly: first.PolyResult) -> int:
    integers: first.KioFn[int, int] = poly.advance()
    return integers(17)


def captured(value: first.CapturedResult[int, str]) -> first.CapturedResult[int, str]:
    return value
