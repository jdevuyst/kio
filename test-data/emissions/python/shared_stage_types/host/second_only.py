import stages_second as second


def selected(poly: second.PolyResult) -> str:
    texts: second.KioFn[str, str] = poly.advance()
    return texts("selected")


def applied(value: second.AppliedResult[second.BoxConstructor]) -> second.AppliedResult[second.BoxConstructor]:
    return value
