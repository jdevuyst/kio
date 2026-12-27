from __future__ import annotations

import inspect
from typing import TYPE_CHECKING, TypeVar, cast

from named_rows import BoxStorage, as_tuple3, create, from_tuple3

if TYPE_CHECKING:
    from named_rows import Box, Group, NamedRowsHost, Reversed

T = TypeVar("T")


class Api:
    def __init__(self) -> None:
        self.stored: list[object] = []
        self.calls: list[str] = []

    def pack(self, value: T) -> Box[T]:
        self.calls.append("pack")
        self.stored.append(value)
        return BoxStorage[T].from_native(value)

    def unpack(self, value: Box[T]) -> T:
        self.calls.append("unpack")
        return cast(T, BoxStorage[T].to_native(value))


class Host:
    def __init__(self) -> None:
        self.api = Api()

    def text_to_kio(self, value: str) -> str:
        self.api.calls.append("role in")
        return value

    def text_from_kio(self, value: str) -> str:
        self.api.calls.append("role out")
        return value


host = Host()
typed: NamedRowsHost[str] = host
api = create(typed).api
row = api.Contact.from_fields({"name": "Ada", "email": "ada@example.test"})
sealed = api.box(row)
recovered = api.unbox_contact(sealed)
assert recovered is row and host.api.stored[0] is row
fields = api.Contact.fields(recovered)
email: str = fields["email"]
assert email == "ada@example.test" and fields["name"] == "Ada"
assert host.api.calls == ["pack", "unpack"]

with_tail = api.WithTail.from_fields({"name": "Ada", "_1": sealed})
assert api.WithTail.fields(with_tail)["_1"] is sealed
with_applied = api.WithAppliedField.from_fields({"name_of": sealed, "email": email})
assert api.WithAppliedField.fields(with_applied)["name_of"] is sealed

writable = api.WriteRecord.from_fields({"name": "Ada", "write_only": "write"})
assert api.observe_write(writable) == "write"
write_fields = api.WriteRecord.fields(writable)
assert write_fields["name"] == "Ada" and write_fields["write_only"] is writable["right"]

readable = api.view_read("Ada", "read")
reconstructed = api.ReadRecord.from_fields({"name": "Grace", "read_only": readable["right"]})
read_fields = api.ReadRecord.fields(reconstructed)
assert read_fields["name"] == "Grace" and read_fields["read_only"] == "read"

hidden = api.hide("opaque")
hidden_row = api.HiddenRecord.from_fields({"name": "Ada", "hidden": hidden})
assert api.HiddenRecord.fields(hidden_row)["hidden"] is hidden
packed = api.pack_text("existential")
packed_row = api.PackedRecord.from_fields({"name": "Ada", "packed": packed})
assert api.PackedRecord.fields(packed_row)["packed"] is packed

step = api.triple(4, True, row)
index, replay, tail = as_tuple3(step)
assert index == 4 and replay and tail is row
assert api.as_tuple3(step) is step
changed = api.keep_triple(from_tuple3((index, False, tail)))
changed_index, changed_flag, changed_row = as_tuple3(changed)
assert changed_index == 4 and not changed_flag and changed_row is row
assert api.Contact.fields(changed_row)["email"] == email
assert "api.pack" in (inspect.getdoc(create) or "")
assert "text_to_kio" in (inspect.getdoc(create) or "")
assert str(inspect.signature(create)) == "(host)"
assert str(inspect.signature(api.triple)) == "(first_value, middle, last, /)"
assert "as_tuple3(result)" in (inspect.getdoc(api.triple) or "")
assert str(inspect.signature(api.Name.mk)) == "(payload, /)"
assert str(inspect.signature(api.Name.get)) == "(value, /)"
assert str(inspect.signature(as_tuple3)) == "(value, /)"
print("named row views ok")

reversed_pair: Reversed[int, str] = {"left": "Ada", "right": 7}
group: Group[int, str] = {"left": "Grace", "right": reversed_pair}
flat_group: tuple[str, str, int] = as_tuple3(api.keep_group(group))
assert flat_group == ("Grace", "Ada", 7)
rebuilt_group = api.keep_group(from_tuple3(flat_group))
assert rebuilt_group == group

packed_group: Group[int, str] = from_tuple3(flat_group)
stored_group = api.box(packed_group)
assert host.api.stored[-1] is packed_group
assert api.unbox_group(stored_group) is packed_group
