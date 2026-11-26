from consumer import api, hidden_row, writable

api.ReadRecord.from_fields({"name": "Ada", "read_only": "read"})
leaked: str = api.WriteRecord.fields(writable)["write_only"]
api.HiddenRecord.from_fields({"name": "Ada", "hidden": "forged"})
api.HiddenRecord.fields(hidden_row)["hidden"].payload
api.Contact.from_fields({"name": "Ada", "email": 7})
api.Contact.fields({"name": "Ada", "email": "ada@example.test"})
api.PackedRecord.from_fields({"name": "Ada", "packed": "forged"})
