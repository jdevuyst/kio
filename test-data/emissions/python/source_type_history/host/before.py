from __future__ import annotations

from typing import TYPE_CHECKING

from source_history import LookupResult_, Name, create_source_history
if TYPE_CHECKING:
    from source_history import Address, Contact, ContactFields, LookupResult, SourceHistoryHost


class Provider:
    def lookup(self, id: Name, /) -> LookupResult:
        api.Name.get(id)
        fields: ContactFields = {"name": None, "email": None}
        contact: Contact = api.Contact.from_fields(fields)
        return {"tag": "left", "value": contact}


class Host:
    api = Provider()


host: SourceHistoryHost = Host()
package = create_source_history(host)
api = package.api
result = api.run(api.Name.mk())
assert result["tag"] == "left" and api.Contact.fields(result["value"])["email"] is None
address: Address = {"left": result["value"], "right": api.Email.mk()}
assert api.address(address)["left"] == result["value"]
other: LookupResult_ = package.later.LookupResult.mk()
assert type(other) is LookupResult_
package.later.LookupResult.get(other)
print("typed lookup and row fields ok")
