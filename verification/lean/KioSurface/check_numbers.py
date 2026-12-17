"""Round exact decimal midpoints and their neighbours through Kio's literal code."""
from pathlib import Path
import sys

from compare_native import compare, definition


def decimal(n, exp):
    """Return n * 2^exp and the next decimal on either side, using integers only."""
    places = max(0, -exp) + 2
    exact = (n * 5**places) << (exp + places)
    for adjustment in (-1, 0, 1):
        digits = str(exact + adjustment).zfill(places + 1)
        yield digits[:-places] + "." + digits[-places:]


def witnesses():
    # At each exponent take an even and odd lower endpoint, including
    # the carry into the next binade and the overflow threshold.
    for width, bias, frac in [(32, 127, 23), (64, 1023, 52)]:
        for field in range(2 * bias + 1):
            for tail in [0, 1, (1 << frac) - 1]:
                lower = (field << frac) + tail
                significand = tail + ((1 << frac) if field else 0)
                exp = max(field, 1) - bias - frac
                midpoint = 2 * significand + 1
                for text, bits in zip(decimal(midpoint, exp - 1),
                                      [lower, lower + (lower & 1), lower + 1]):
                    yield width, text, bits
                    yield width, "-" + text, bits | (1 << (width - 1))


def production(src):
    return (definition(src, "pub(crate) fn float_decimal(")
            + definition(src, "fn scientific_decimal("))


if __name__ == "__main__":
    source = Path(__file__).resolve().parents[3] / "kio-rs/src/numeric_literal.rs"
    build = Path(sys.argv[1])
    table = build / "midpoints.tsv"
    with table.open("w", encoding="ascii") as out:
        for row in witnesses():
            print(*row, file=out)
    compare(table, build, "numbers", "numeric.rs", production(source.read_text(encoding="utf-8")),
            flags=("-O",))
