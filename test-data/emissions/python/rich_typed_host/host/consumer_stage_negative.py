from rich_typed_host import ApplyPolyF as Poly, KioFn


def wrong(poly: Poly) -> int:
    integers: KioFn[int, int] = poly.advance()
    return integers("wrong")
