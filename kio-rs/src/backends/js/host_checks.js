
// Independently loaded modules share the symbol. Each wrapper owns its
// continuation. A proxy or a copy must still run its own call behavior.
const __kioCheckedCall = Symbol.for("kio.host_boundary.call.v1");
const __kioLocalCalls = new WeakMap();
function __kioForwardedCall(fn) {
  const local = __kioLocalCalls.get(fn);
  if (local) return local;
  // Callable proxies have native function text. Test the computed
  // method form before descriptor lookup, which can run a proxy trap.
  if (!Function.prototype.toString.call(fn).startsWith("[")) return undefined;
  const layer = Object.getOwnPropertyDescriptor(fn, __kioCheckedCall)?.value;
  return layer?.wrapper === fn ? layer.enter : undefined;
}

// One stack per package instance. Observations last only through the call
// that owns them. A retained callback starts a new frame when it runs.
function __kioHostChecks(checks, views, stores) {
  const active = [];
  function fail(path, reason) {
    throw new TypeError("Kio host check: " + path + ": " + reason);
  }
  function verify() {
    for (const frame of active) {
      for (const read of frame) read();
    }
  }
  function field(object, key, path, frame) {
    if (object === null || typeof object !== "object" || !(key in object)) {
      fail(path, "missing field " + key);
    }
    const value = object[key];
    if (frame) frame.push(() => {
      if (!(key in object) || !Object.is(object[key], value)) fail(path, "shared field changed");
    });
    return value;
  }
  function primitive(role, value, path) {
    if (role === null) return value;
    let valid;
    if (role === "str") valid = typeof value === "string";
    else if (role === "bool") valid = typeof value === "boolean";
    else if (role === "f32") valid = Number.isFinite(value) && Math.abs(value) <= (2 - 2 ** -23) * 2 ** 127;
    else if (role === "f64") valid = Number.isFinite(value);
    else {
      const bits = Number(role.slice(1));
      const signed = role[0] === "i";
      if (bits > 32) {
        valid = typeof value === "bigint" &&
          (signed ? BigInt.asIntN(bits, value) : BigInt.asUintN(bits, value)) === value;
      } else {
        const limit = 2 ** (bits - (signed ? 1 : 0));
        valid = Number.isInteger(value) && value >= (signed ? -limit : 0) && value < limit;
      }
    }
    if (!valid) fail(path, "expected " + role);
    return value;
  }

  function checked(fn, domains, result, path, stage = false) {
    // Keep the package stack and the original function inside this closure.
    // Each step checks one boundary and returns the next step, if any.
    function enter(call) {
      if (!call.frames.has(active)) {
        verify();
        const frame = [];
        call.frames.set(active, {frame, verify});
        active.push(frame);
      }
      if (call.args.length !== domains.length) fail(path, "expected " + domains.length + " arguments");
      const {frame} = call.frames.get(active);
      call.args = call.args.map((v, i) => domains[i](v, path + " argument " + (i + 1), frame));
      call.returns.push({result, path});
      let target = fn;
      if (stage) {
        if (call.stages.has(enter)) fail(path, "cyclic advance()");
        call.stages.add(enter);
        call.receiver = fn;
        target = fn.advance;
        if (typeof target !== "function") fail(path, "expected advance()");
      }
      const next = __kioForwardedCall(target);
      if (!next) call.answer = Reflect.apply(target, call.receiver, call.args);
      return next;
    }
    const wrapped = { [__kioCheckedCall](...args) {
      const frames = new Map();
      const returns = [];
      const call = {frames, returns, stages: new Set(), args, receiver: this};
      try {
        let next = enter;
        while (next) next = next(call);
        for (const state of frames.values()) state.verify();
        let answer = call.answer;
        for (let i = returns.length - 1; i >= 0; i--) {
          const {result, path} = returns[i];
          answer = result(answer, path + " result", null);
        }
        return answer;
      } finally {
        for (const stack of frames.keys()) stack.pop();
      }
    } }[__kioCheckedCall];
    __kioLocalCalls.set(wrapped, enter);
    const layer = Object.freeze({wrapper: wrapped, enter});
    Object.defineProperty(wrapped, __kioCheckedCall, {value: layer});
    Object.defineProperty(wrapped, "length", {value: domains.length});
    return wrapped;
  }

  // Functions take one semantic domain, including null for Unit. Named
  // calls have already been grouped by the compiler's execution layout.
  function unit(value, path) {
    if (value !== null) fail(path, "expected unit (null)");
    return value;
  }
  function product(parts) {
    if (!parts.length) return unit;
    return parts.reduceRight((right, left) => (v, path, frame) => {
      const x = field(v, "_0", path + "._0", frame);
      const y = field(v, "_1", path + "._1", frame);
      const a = left(x, path + "._0", frame);
      const b = right(y, path + "._1", frame);
      if (Object.is(a, x) && Object.is(b, y)) return v;
      const copy = {_0: a, _1: b};
      field(copy, "_0", path + "._0", frame);
      field(copy, "_1", path + "._1", frame);
      return copy;
    });
  }
  function sum(parts) {
    return parts.reduceRight((right, left) => (v, path, frame) => {
      if (!v || typeof v !== "object" || ("_0" in v) === ("_1" in v)) {
        fail(path, "expected exactly one sum alternative");
      }
      const key = "_0" in v ? "_0" : "_1";
      const other = key === "_0" ? "_1" : "_0";
      if (frame) frame.push(() => { if (other in v) fail(path, "sum alternative changed"); });
      const payload = field(v, key, path + "." + key, frame);
      const value = (key === "_0" ? left : right)(payload, path + "." + key, frame);
      if (Object.is(value, payload)) return v;
      const copy = {[key]: value};
      field(copy, key, path + "." + key, frame);
      if (frame) frame.push(() => { if (other in copy) fail(path, "sum alternative changed"); });
      return copy;
    });
  }
  const opaque = value => value;
  function shape(plan, index, env, args = []) {
    const node = plan.uses[index];
    const child = i => shape(plan, i, env);
    switch (node.kind) {
      case "unit": return unit;
      case "bottom": return (_, path) => fail(path, "bottom has no value");
      case "bound": return env.get(node.binder)?.(args) ?? opaque;
      case "apply": {
        const params = node.args.map(i => more => shape(plan, i, env, more));
        return shape(plan, node.constructor, env, params.concat(args));
      }
      case "product": return product(node.args.map(child));
      case "sum": return sum(node.args.map(child));
      case "function": {
        const domain = product(node.slots.map(child));
        const result = child(node.result);
        return (fn, path) => {
          if (typeof fn !== "function") fail(path, "expected a callback");
          return checked(fn, [domain], result, path + " callback");
        };
      }
      case "forall": {
        const result = child(node.result);
        return (v, path) => {
          if (typeof v?.advance !== "function") fail(path, "expected advance()");
          return __kioPoly(checked(v, [], result, path + ".advance()", true));
        };
      }
      case "nominal": {
        const {frame, module, name} = node.name;
        const host = checks.hosts[frame];
        if (host) return (v, path) => primitive(host.role, v, path);
        const view = views.get(JSON.stringify([module, name]));
        if (!view || view.sealed) return (v, path) => {
          if (!stores.get(frame)?.has(v)) fail(path, "expected " + name + " from this package");
          return v;
        };
        const payload = checks.payloads[frame];
        const bindings = new Map(payload.binders.map((id, i) => [id, args[i]]));
        return (v, path, reads) => {
          const at = path + "." + view.key;
          const raw = field(v, view.key, at, reads);
          const value = shape(payload.plan, payload.root, bindings)(raw, at, reads);
          if (Object.is(raw, value)) return v;
          const copy = {[view.key]: value};
          field(copy, view.key, at, reads);
          return copy;
        };
      }
      default: throw new Error("invalid boundary shape");
    }
  }
  function bind(key, fn) {
    const site = checks.sites[key];
    const use = i => shape(site.plan, i, new Map());
    const domains = site.domains.map(slots => product(slots.map(use)));
    const result = use(site.result);
    return checked(fn, domains, result, site.label);
  }

  bind.row = (label, view) => {
    const {plan, fields} = checks.rows[label];
    const empty = new Map();
    const canonical = shape(plan, plan.root, empty);
    function named(construct) {
      const parts = fields.map(part => {
        const member = construct ? part.constructor : part.projector;
        if (!member) return shape(plan, part.slot, empty);
        const site = checks.sites[member.site];
        const env = new Map(member.bindings.map(([binder, arg]) =>
          [binder, more => shape(plan, arg, empty, more)]));
        const use = i => shape(site.plan, i, env);
        return construct ? product((site.domains[0] ?? []).map(use)) : use(site.result);
      });
      return (value, path, frame) => {
        const copy = {};
        for (let i = 0; i < fields.length; i++) {
          const key = fields[i].key;
          const at = path + "." + key;
          const raw = field(value, key, at, frame);
          Object.defineProperty(copy, key, {
            value: parts[i](raw, at, frame), enumerable: true, configurable: true, writable: true
          });
          field(copy, key, at, frame);
        }
        return copy;
      };
    }
    return {
      fromFields: checked(view.fromFields, [named(true)], canonical, label + ".fromFields"),
      fields: checked(view.fields, [canonical], named(false), label + ".fields"),
    };
  };
  return bind;
}
