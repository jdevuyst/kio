import importlib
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


wrong = Host()
wrong.observe = 5
bad(lambda: probe.create(wrong).api.ping(), "observe", "expected a host function")
host = Host()
api = probe.create(host).api
second = probe.create(host).api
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

print("checked")
