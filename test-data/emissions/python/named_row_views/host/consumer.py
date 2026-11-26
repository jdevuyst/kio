from __future__ import annotations

from typing import TYPE_CHECKING, TypeVar, cast

from named_rows import BoxStorage, create_named_rows

if TYPE_CHECKING:
    from named_rows import Box, NamedRowsHost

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
api = create_named_rows(typed).api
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
print("named row views ok")
