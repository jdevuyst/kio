from row_history import create_row_history

api = create_row_history().api
assert api.child_() is None
assert not hasattr(api, "child")
print("removed alias unreachable; surviving child_ unchanged")
