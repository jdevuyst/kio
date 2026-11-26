from typing import TYPE_CHECKING

from consumer import Sum

if TYPE_CHECKING:
    from opaque_substitution import (
        KioApply1,
        BoxConstructor,
        OpaqueSubstitution,
        PutRightResultTypeArgument1,
    )


def wrong(pkg: OpaqueSubstitution[int, str]) -> KioApply1[BoxConstructor, Sum[int, str]]:
    selected: KioApply1[BoxConstructor, PutRightResultTypeArgument1[int, bool]] = pkg.api.put_right(True)
    return selected
