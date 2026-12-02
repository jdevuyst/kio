from row_history import create

api = create().api
assert api.child_() is None
assert not hasattr(api, "child")
print("removed alias unreachable; surviving child_ unchanged")
