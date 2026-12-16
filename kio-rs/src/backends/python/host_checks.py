

# Each crossing adds a contract. Traverse those contracts iteratively so
# passing a function back and forth never consumes the Python call stack.
class _CheckedFunction(_KioFunction):
    __slots__ = ("_check",)

    def __init__(self, check):
        self._check = check
        super().__init__(lambda value: _invoke_checked(check, [value]))


class _CheckedStage(_KioPoly):
    __slots__ = ("_check",)

    def __init__(self, check):
        self._check = check
        super().__init__(lambda: _invoke_checked(check, []))


# A second import creates distinct classes. Only unwrap the exact carrier
# from each module, never a subclass or a host object forwarding attributes.
_CheckedFunction._kio_checked_function_v1 = _CheckedFunction
_CheckedStage._kio_checked_stage_v1 = _CheckedStage


def _is_checked(value, marker):
    cls = type(value)
    return type(cls) is type and vars(cls).get(marker) is cls


def _invoke_checked(check, args):
    frames = {}
    returns = []
    try:
        while True:
            runtime, fn, domains, result, path = check
            if runtime not in frames:
                runtime._verify()
                frames[runtime] = []
                runtime._active.append(frames[runtime])
            returns.append((result, path))
            if domains is None:
                if _is_checked(fn, "_kio_checked_stage_v1"):
                    check = fn._check
                    continue
                advance = getattr(fn, "advance", None)
                if not callable(advance):
                    runtime._fail(path, "expected advance()")
                answer = advance()
            else:
                if len(args) != len(domains):
                    runtime._fail(path, f"expected {len(domains)} arguments")
                args = [
                    domain(value, f"{path} argument {i}", frames[runtime])
                    for i, (domain, value) in enumerate(zip(domains, args), 1)
                ]
                if _is_checked(fn, "_kio_checked_function_v1"):
                    check = fn._check
                    continue
                answer = fn(*args)
            break
        for runtime in frames:
            runtime._verify()
        for result, path in reversed(returns):
            answer = result(answer, path + " result", None)
        return answer
    finally:
        for runtime in frames:
            runtime._active.pop()


# A checked runtime owns one stack per package instance. No observations
# escape a call, even when a callback is retained or a host raises.
class _CheckedRuntime(_PackageRuntime):
    def __init__(self, compiled, host):
        self._active = []
        self._roles = {
            b["name"]["frame"]: b["role"] for b in compiled.boundary["host_bindings"]
        }
        super().__init__(compiled, host)

    @staticmethod
    def _fail(path, reason):
        raise TypeError(f"Kio host check: {path}: {reason}")

    def _verify(self):
        for frame in self._active:
            for read in frame:
                read()

    def _field(self, obj, key, path, frame, tag=False):
        def read():
            if not isinstance(obj, dict) or key not in obj:
                self._fail(path, f"missing field {key}")
            return obj[key]

        value = read()
        if frame is not None:
            def check():
                current = read()
                if current is not value and not (
                    tag and type(current) is str and current == value
                ):
                    self._fail(path, "shared field changed")
            frame.append(check)
        return value

    def _unit(self, value, path, frame):
        if value is not None:
            self._fail(path, "expected unit (None)")
        return value

    def _parts(self, parts, choice=False):
        if not parts:
            return self._unit

        def walk(value, path, frame):
            def step(v, at, i):
                if i == len(parts) - 1:
                    return parts[i](v, at, frame)
                if choice:
                    tag = self._field(v, "tag", at + ".tag", frame, True)
                    if type(tag) is not str or tag not in ("left", "right"):
                        self._fail(at + ".tag", "expected left or right")
                    raw = self._field(v, "value", at + ".value", frame)
                    if tag == "left":
                        payload = parts[i](raw, at + ".value", frame)
                    else:
                        payload = step(raw, at + ".value", i + 1)
                    if payload is raw:
                        return v
                    copy = {"tag": tag, "value": payload}
                    self._field(copy, "tag", at + ".tag", frame, True)
                    self._field(copy, "value", at + ".value", frame)
                    return copy
                x = self._field(v, "left", at + ".left", frame)
                y = self._field(v, "right", at + ".right", frame)
                left = parts[i](x, at + ".left", frame)
                right = step(y, at + ".right", i + 1)
                if x is left and y is right:
                    return v
                copy = {"left": left, "right": right}
                self._field(copy, "left", at + ".left", frame)
                self._field(copy, "right", at + ".right", frame)
                return copy

            return step(value, path, 0)

        return walk

    def _shape(self, plan, index, env, arguments=()):
        node = plan["uses"][index]
        kind = node["kind"]

        def child(i):
            return self._shape(plan, i, env)

        if kind == "unit":
            return self._unit
        if kind == "bottom":
            return lambda v, path, frame: self._fail(path, "bottom has no value")
        if kind == "bound":
            bound = env.get(node["binder"])
            if bound is not None:
                return bound(arguments)
            return lambda v, path, frame: v
        if kind == "apply":
            args = tuple(
                lambda more, i=i: self._shape(plan, i, env, more)
                for i in node["args"]
            )
            return self._shape(plan, node["constructor"], env, args + arguments)
        if kind in ("product", "sum"):
            return self._parts([child(i) for i in node["args"]], kind == "sum")
        if kind == "function":
            domain = self._parts([child(i) for i in node["slots"]])
            result = child(node["result"])

            def checked_function(fn, path, frame):
                if not callable(fn):
                    self._fail(path, "expected a callback")
                return _CheckedFunction((self, fn, [domain], result, path + " callback"))

            return checked_function
        if kind == "forall":
            result = child(node["result"])

            def checked_stage(value, path, frame):
                if not callable(getattr(value, "advance", None)):
                    self._fail(path, "expected advance()")
                return _CheckedStage((self, value, None, result, path + ".advance()"))

            return checked_stage
        if kind != "nominal":
            raise RuntimeError("invalid boundary shape")
        name = node["name"]
        key = name["frame"]
        host = _KIO_CHECKS["hosts"].get(key)
        if host is not None:
            if not host["carrier"]:
                return lambda v, path, frame: v
            carrier = self.compiled.host_type_carriers["KioHostType_" + key]
            payload = None
        else:
            carrier, wrap, unwrap = self.compiled.nominal_newtypes[key]
            payload = _KIO_CHECKS["payloads"].get(key)

        def checked_nominal(v, path, frame):
            if type(v) is not carrier:
                self._fail(path, "expected " + name["name"] + " from this package")
            if payload is None:
                return v
            bindings = dict(zip(payload["binders"], arguments))
            check = self._shape(payload["plan"], payload["root"], bindings)
            raw = unwrap(v)
            converted = check(raw, path + "." + name["name"], frame)
            return v if raw is converted else wrap(converted)

        return checked_nominal

    def _checked(self, site, fn):
        info = _KIO_CHECKS["sites"][site["key"]]
        if not callable(fn):
            self._fail(info["label"], "expected a host function")
        plan = info["plan"]
        domains = [
            self._parts([self._shape(plan, i, {}) for i in slots])
            for slots in info["domains"]
        ]
        result = self._shape(plan, info["result"], {})
        return _KioNamedFunction(
            len(domains),
            lambda args: _invoke_checked((self, fn, domains, result, info["label"]), args),
            info["label"],
        )

    def _direct_callable(self, site):
        return self._checked(site, super()._direct_callable(site))

    def _host_fn(self, name, module_path, required=True):
        fn = super()._host_fn(name, module_path, required)
        if not required:
            return fn
        key = (tuple(module_path.split("/")), "host_function", name)
        return self._checked(self.compiled.sites[key], fn)

    def _role_adapter(self, binding, direction, value):
        import math
        self._verify()
        name = _KIO_ROLE_ADAPTERS[binding["frame"]][direction]
        adapter = _get_member(self.host, name)
        if not callable(adapter):
            self._fail(name, "expected a callable role adapter")
        result = adapter(value)
        self._verify()
        if direction == "to_kio":
            key = binding["frame"]
            role = self._roles[key]
            if role == "bool":
                valid = type(result) is bool
            elif role == "str":
                valid = type(result) is str
            elif role in ("f32", "f64"):
                valid = type(result) is float and math.isfinite(result)
                if valid and role == "f32":
                    valid = abs(result) <= float.fromhex("0x1.fffffep+127")
            else:
                signed = role.startswith("i")
                limit = 1 << (int(role[1:]) - int(signed))
                valid = type(result) is int and (-limit if signed else 0) <= result < limit
            if not valid:
                self._fail(_KIO_ROLE_ADAPTERS[key][direction] + " result", "expected " + role)
        return result
