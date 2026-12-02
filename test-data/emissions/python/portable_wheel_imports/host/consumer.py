from __future__ import annotations

import sys
from calendar import month_name
from importlib.metadata import distribution
from json import loads
from typing import TYPE_CHECKING, Optional

import acme_calendar
import calendar_
import json_
import tomllib_
import typing_
import winreg_

if TYPE_CHECKING:
    from typing_ import Typing

if sys.platform == "win32":
    import winreg

    assert winreg.KEY_READ


def contains_module(distribution_name: str, module_name: str) -> bool:
    files = distribution(distribution_name).files
    assert files is not None
    return any(path.as_posix() == f"{module_name}/__init__.py" for path in files)


assert month_name[1] == "January"
assert loads("null") is None
for name in ("calendar", "json", "typing", "tomllib", "winreg"):
    assert contains_module(name, f"{name}_")
assert contains_module("acme-calendar", "acme_calendar")

package: Typing = typing_.create(object())
result: Optional[str] = package.api.echo()
assert result is None

assert calendar_.create(object()).api.echo() is None
assert json_.create(object()).api.echo() is None
assert winreg_.create(object()).api.echo() is None
assert tomllib_.create(object()).api.echo() is None
assert acme_calendar.create(object()).api.echo() is None
print("portable wheel imports ok")
