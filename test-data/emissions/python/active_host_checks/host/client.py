import importlib
import inspect
import sys
from pathlib import Path

import probe


def bad(fn, *parts):
    try:
        fn()
    except TypeError as error:
        text = str(error)
        assert "Kio host check" in text and all(s in text for s in parts), text
        return
    raise AssertionError(parts)


class Box:
    def __eq__(self, other):
        raise AssertionError("must not compare opaque boxes")


class Stable(dict):
    def __getitem__(self, key):
        return super().__getitem__(key)


class Host:
    def __init__(self):
        self.api = self
        self.calls = []
        self.action = lambda value: None
        self.convert = lambda value: value == "yes"

    def observe(self):
        self.calls.append("kio")

    def touch(self, value):
        return self.action(value)

    def receive(self, f):
        self.saved = f

    def flag_to_kio(self, value):
        self.calls.append("convert")
        return self.convert(value)

    def flag_from_kio(self, value):
        raise AssertionError("unexpected conversion")


class Stage:
    def advance(self):
        return 1


assert str(inspect.signature(probe.create)) == "(host)"
try:
    probe.create()
except TypeError as error:
    assert "host" in str(error), error
else:
    raise AssertionError("accepted an omitted host")

for incomplete in (None, {}):
    try:
        probe.create(incomplete)
    except RuntimeError as error:
        message = str(error)
        assert message.startswith("missing host item: "), message
        assert "api.observe" in message and "flag_to_kio" in message, message
    else:
        raise AssertionError("accepted an incomplete host")

wrong = Host()
wrong.observe = 5
bad(lambda: probe.create(wrong).api.ping(), "observe", "expected a host function")
host = Host()
api = probe.create(host).api
second = probe.create(host).api
assert str(inspect.signature(api.ping)) == "()"
assert str(inspect.signature(api.grouped)) == "(p0, pair, /)"
assert api.visit.__name__ == "visit" and api.visit.__qualname__ == "api.visit"
assert str(inspect.signature(api.visit)) == "(data, /)"
try:
    api.visit()
except TypeError as error:
    assert str(error) == "api.visit expected 1 args, got 0", error
else:
    raise AssertionError("wrong argument count accepted")
try:
    api.visit(data=None)
except TypeError:
    pass
else:
    raise AssertionError("keyword argument accepted")

box = Box()
alias = {"left": None, "right": None}
pair = {"left": box, "right": alias}
assert api.grouped(None, alias) == alias
bad(lambda: api.grouped(1, alias), "grouped", "argument 1", "unit")
bad(lambda: api.grouped(None, {"left": None, "right": 1}), "grouped", "argument 2.right", "unit")
bad(lambda: api.discard(lambda _: 1), "discard", "callback", "result", "unit")
# The callback must return through bounce before discard sees the result.
bad(lambda: api.discard(api.bounce(lambda _: 1)), "bounce", "callback", "result", "unit")
assert host.calls == []
bad(lambda: api.bounce(lambda _: True)(None), "bounce", "result", "unit")
identity = api.bounce(lambda value: value)
bad(lambda: identity(), "bounce", "result", "callback", "expected 1 argument")
bad(lambda: identity(None, None), "bounce", "result", "callback", "expected 1 argument")
bad(lambda: identity(other=None), "bounce", "result", "callback", "expected 1 argument")
assert identity(domain=None) is None
assert identity(None) is None
polymorphic = api.relay(probe.kio_lift_stage(Stage()))
bad(lambda: polymorphic.advance(None), "relay", "result", "advance", "expected 0 arguments")
bad(lambda: polymorphic.advance(other=None), "relay", "result", "advance", "expected 0 arguments")
bad(lambda: api.relay(probe.kio_lift_stage(Stage())).advance(), "advance", "result", "callback")
api.choose("no")
assert host.calls == ["convert"]
host.convert = lambda _: 1
bad(lambda: api.choose("yes"), "flag_to_kio", "result", "bool")
assert host.calls == ["convert", "convert"]
host.calls.clear()
bad(lambda: api.either({"value": None, "tag": "bad"}), "either", "tag")
assert api.either({"value": None, "tag": "left"}) == {"value": None, "tag": "left"}
bad(lambda: api.secret(object()), "secret", "Secret")
api.secret(api.Secret.mk())
bad(lambda: api.Visible.mk({"left": None, "right": 1}), "Visible.mk", ".right")
assert api.Visible.get(api.Visible.mk(alias)) is alias
host.action = lambda _: 5
bad(lambda: api.visit(pair), "touch", "result", "unit")
host.action = lambda _: alias.update(left=1)
bad(lambda: api.visit(pair), "visit", ".right.left", "changed")
alias["left"] = None


def reenter(_):
    alias["right"] = True
    second.ping()
    api.ping()


host.action = reenter
bad(lambda: api.visit(pair), "visit", ".right.right", "changed")
assert host.calls == ["kio"]
alias["right"] = None
host.action = lambda v: setattr(v["left"], "changed", 1)
api.visit(Stable(pair))
assert box.changed == 1
host.action = lambda v: v.update(left=Box())
bad(lambda: api.visit(pair), "visit", ".left", "changed")
pair["left"] = box
original = RuntimeError("host")


def throw(_):
    alias["left"] = 1
    raise original


host.action = throw
try:
    api.visit(pair)
    raise AssertionError("missing host exception")
except RuntimeError as error:
    assert error is original
api.ping()
api.give()
bad(lambda: host.saved(1), "receive", "callback", "argument 1")
host.saved(None)
assert host.calls == ["kio", "kio", "kio"]


def fresh_module():
    # Keep existing instances alive while importing an independent copy.
    for module in list(sys.modules):
        if module == "probe" or module.startswith("probe."):
            del sys.modules[module]
    return importlib.import_module("probe")


def crossings(package, first, other, reloaded):
    trace = []
    callback = first.bounce(lambda _: trace.append("call"))

    class Stage:
        def advance(self):
            trace.append("advance")
            return callback

    poly = package.kio_lift_stage(Stage())
    for i in range(1200):
        instance = (first, other, reloaded)[i % 3]
        callback = instance.bounce(callback)
        poly = instance.relay(poly)
    assert callback(None) is None
    assert poly.advance()(None) is None
    return callback, trace


ordinary_root = Path("workdir/out/ordinary/src").resolve()
sys.path.insert(0, str(ordinary_root))
ordinary = fresh_module()
assert Path(ordinary.__file__).resolve().is_relative_to(ordinary_root)
_, plain = crossings(
    ordinary, ordinary.create(host).api, ordinary.create(host).api, fresh_module().create(host).api
)
sys.path.pop(0)
peer = fresh_module().create(host).api
callback, visits = crossings(probe, api, second, peer)
assert plain == ["call", "advance", "call"]
assert visits == plain
bad(lambda: callback(1), "bounce", "argument 1")


def through_peer(_):
    alias["left"] = 1
    return callback(None)


alias["left"] = None
host.action = through_peer
bad(lambda: api.visit(pair), "visit", ".right.left", "changed")
assert visits == plain
alias["left"] = None


class Delegate:
    def __getattr__(self, key):
        return getattr(callback, key)

    def __call__(self, arg):
        visits.append("delegate")
        return callback(arg)


assert peer.bounce(Delegate())(None) is None
assert visits == plain + ["delegate", "call"]
stage = Stage()
stage.advance = lambda: callback
retained = api.relay(stage)
stage.advance = 1
bad(retained.advance, "relay", "advance", "expected")
host.flag_to_kio = 1
bad(lambda: api.choose("no"), "flag_to_kio", "callable")

# Replacing a callable by another valid one still changes an active field.
for original in (True, False):
    for key in ("tag", "value"):
        choice = {"tag": "right", "value": lambda _: None}

        def change(received):
            target = choice if original else received
            target[key] = "left" if key == "tag" else lambda _: None

        bad(lambda: api.pass_choice(choice, change), "." + key, "changed")

row_input = {"mark": None, "visible": {"left": None, "right": None}, "_2": None}
for client in (ordinary.create(Host()).api, api):
    row = client.Row.from_fields(row_input)
    assert client.Row.fields(row) == row_input
    assert client.Mark.get(row["left"]) is None
    assert client.Data.fields(client.Data.from_fields({"mark": None, "_1": box}))["_1"] is box
    event = client.Event.from_fields({"sink": None, "source": client.stored(None), "_2": lambda x: x})
    event_fields = client.Event.fields(event)
    assert client.read_sink(event_fields["sink"]) is None
    assert event_fields["source"] is None and event_fields["_2"](None) is None

bad(lambda: api.Row.from_fields(), "Row.from_fields", "expected 1 argument")
bad(lambda: api.Row.fields(row, row), "Row.fields", "expected 1 argument")
assert api.Row.fields(value=api.Row.from_fields(fields=row_input)) == row_input

bag = probe.BagStorage.from_native(box)
assert api.Storage.fields(api.Storage.from_fields({"mark": None, "_1": bag}))["_1"] is bag
bad(lambda: api.Storage.from_fields({"mark": None, "_1": box}), "Storage.from_fields", "argument 1._1", "Bag")
bad(lambda: api.Row.from_fields(dict(row_input, mark=1)), "Row.from_fields", "argument 1.mark", "unit")
bad(lambda: api.Row.from_fields(dict(row_input, _2=1)), "Row.from_fields", "argument 1._2", "unit")
bad(lambda: api.Row.fields(dict(row, right=dict(row["right"], right=1))),
    "Row.fields", "argument 1.right.right", "unit")
bad(lambda: api.Data.from_fields({"mark": None}), "Data.from_fields", "argument 1._1", "missing")
bad(lambda: api.Data.fields({"left": row["left"]}), "Data.fields", "argument 1.right", "missing")
input_event = {"sink": None, "source": api.stored(None), "_2": lambda _: 1}
bad(lambda: api.Event.from_fields(dict(input_event, sink=1)), "Event.from_fields", "argument 1.sink", "unit")
bad(lambda: api.Event.from_fields(dict(input_event, source=object())), "Event.from_fields", "argument 1.source", "Source")
bad(lambda: api.Event.fields(api.Event.from_fields(dict(input_event, source=api.stored(1)))),
    "Event.fields", "result.source", "unit")
saved_event = api.Event.fields(api.Event.from_fields(input_event))
bad(lambda: saved_event["_2"](None), "Event.from_fields", "argument 1._2", "callback", "result", "unit")
bad(lambda: saved_event["_2"](1), "Event.fields", "result._2", "callback", "argument 1", "unit")

peer_row = probe.create(Host()).peer.Row
peer_input = {"mark": {"left": None, "right": None}, "_1": None}
assert peer_row.fields(peer_row.from_fields(peer_input)) == peer_input
bad(lambda: peer_row.from_fields(dict(peer_input, mark=None)), "peer.Row.from_fields", "argument 1.mark", "missing")

print("checked")
