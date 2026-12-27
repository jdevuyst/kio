import types

import app


host = types.SimpleNamespace(
    str_to_kio=lambda value: value,
    str_from_kio=lambda value: value,
    api=types.SimpleNamespace(open=lambda: "live"),
)
pkg = app.create(host)
assert pkg.api.echo("live") == "live"
assert not hasattr(app, "as_tuple3")
assert not hasattr(app, "from_tuple3")
