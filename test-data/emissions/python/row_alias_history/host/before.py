from row_history import create

api = create().api
value = api.child.Record.from_fields({"name": None, "email": None})
assert api.child.Record.fields(value) == {"name": None, "email": None}
assert api.child_() is None
print("older alias owns child; later function owns child_")
