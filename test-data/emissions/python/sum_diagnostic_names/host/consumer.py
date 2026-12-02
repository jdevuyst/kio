from __future__ import annotations
from typing import TYPE_CHECKING

from decisions import _OutcomeLeft, create

if TYPE_CHECKING:
    from decisions import Outcome, Reversed

package = create()
row: Reversed[int, str] = {"left": "Ada", "right": 17}
sent: Outcome[int, str] = {"tag": "left", "value": row}
received: Outcome[int, str] = package.api.relay(sent)
assert received["tag"] == "left"
assert received["value"] is row
assert isinstance(package.api._OutcomeLeft.mk(), _OutcomeLeft)
