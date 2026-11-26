from __future__ import annotations

from typing import TYPE_CHECKING

import parcel
from parcel import _Packet, create_parcel

if TYPE_CHECKING:
    from parcel import PairResult


class Host:
    def text_to_kio(self, value: str, /) -> str:
        return value

    def text_from_kio(self, value: str, /) -> str:
        return value


pkg = create_parcel(Host())
packet: _Packet[str] = pkg.api.seal("enclosed")
assert type(packet) is _Packet
assert pkg.api.open(packet) == "enclosed"
pair: PairResult[str] = pkg.api.pair("enclosed")
assert pair["left"] == pair["right"] == "enclosed"
assert "_Packet" in parcel.__all__
assert all(hasattr(parcel, name) for name in parcel.__all__)
assert "PairResult" not in parcel.__all__
assert not hasattr(parcel, "PairResult")
assert not hasattr(parcel, "_Text")
print("source-affixed public types stay importable")
