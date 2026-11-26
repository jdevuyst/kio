from row_history import create_row_history

api = create_row_history().api
value = api.child.Record.from_fields({"name": None, "email": None})
assert api.child.Record.fields(value) == {"name": None, "email": None}
assert api.child_() is None
print("older alias owns child; later function owns child_")
