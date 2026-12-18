import assert from "node:assert/strict";
import { create } from "../workdir/out/js/probe.js";
import { create as reload } from "../workdir/out/js/probe.js?peer";
import { create as ordinary } from "../workdir/out/ordinary/probe.js";
import { create as ordinaryPeer } from "../workdir/out/ordinary/probe.js?peer";

const calls = [];
let action = () => null;
let saved;
const owner = {
  touch(value) { assert.equal(this, owner); return action(value); },
  observe() { calls.push("kio"); return null; },
  receive(f) { saved = f; return null; },
};
const api = create({api: owner}).api;
const second = create({api: owner}).api;
const peer = reload({api: owner}).api;
const box = {};
const pair = {_0: box, _1: {_0: null, _1: null}};
const alias = pair._1;
function bad(fn, fragment) {
  assert.throws(fn, e => e instanceof TypeError && e.message.includes("Kio host check") && fragment.test(e.message));
}
bad(() => create({api: {...owner, touch: true}}), /touch.*expected a host function/);
assert.deepEqual(api.grouped(null, {_0:null, _1:null}), {_0:null, _1:null});
bad(() => api.grouped(1, {_0:null, _1:null}), /grouped.*argument 1.*unit/);
bad(() => api.grouped(null, {_0:null, _1:1}), /grouped.*argument 2\._1.*unit/);
assert.equal(api.real(0.1), 0.1);
bad(() => api.real(2 ** 128), /real.*argument 1.*f32/);
bad(() => api.discard(() => 42), /discard.*callback.*result.*unit/);
// The callback must return through bounce before discard sees the result.
bad(() => api.discard(api.bounce(() => 42)), /bounce.*callback.*result.*unit/);
assert.deepEqual(calls, []);
bad(() => api.bounce(() => true)(null), /bounce.*callback.*result/);
bad(() => api.relay({advance() { return 0; }}).advance(), /relay.*advance.*result.*callback/);
bad(() => api.choose(1), /choose.*argument 1.*bool/);
bad(() => api.either({_0:null, _1:null}), /either.*sum/);
assert.deepEqual(api.either({_1:null}), {_1:null});
bad(() => api.secret({}), /secret.*argument 1.*Secret/);
api.secret(api.Secret.mk());
bad(() => api.Visible.mk({_0:null, _1:1}), /Visible.mk.*argument 1._1/);
const visible = api.Visible.mk({_0:null, _1:null});
assert.deepEqual(api.Visible.get(visible), {_0:null, _1:null});
action = () => 5;
bad(() => api.visit(pair), /touch.*result.*unit/);
action = () => { alias._0 = false; return null; };
bad(() => api.visit(pair), /visit.*argument 1._1._0.*changed/);
alias._0 = null;
action = () => {
  alias._1 = true;
  second.ping();
  api.ping();
  return null;
};
bad(() => api.visit(pair), /visit.*argument 1._1._1.*changed/);
assert.deepEqual(calls, ["kio"]);
alias._1 = null;
action = v => { v._0.changed = 1; return null; };
api.visit({get _0() {return box;}, get _1() {return alias;}});
assert.equal(box.changed, 1);
action = v => { v._0 = {}; return null; };
bad(() => api.visit(pair), /visit.*argument 1._0.*changed/);
pair._0 = box;
const original = Error("host");
action = () => { alias._0 = 1; throw original; };
assert.throws(() => api.visit(pair), e => e === original);
api.ping();
api.give();
bad(() => saved(1), /receive.*callback.*argument 1/);
saved(null);
assert.deepEqual(calls, ["kio","kio","kio"]);

// Check the same valid host calls with and without boundary checks.
function crossings(first, other, reloaded) {
  const trace = [];
  let callback = first.bounce(() => { trace.push("call"); return null; });
  let poly = first.relay({advance() { trace.push("advance"); return callback; }});
  for (let i = 0; i < 5000; i++) {
    const instance = [first, other, reloaded][i % 3];
    callback = instance.bounce(callback);
    poly = instance.relay(poly);
  }
  assert.equal(callback(null), null);
  assert.equal(poly.advance()(null), null);
  return {callback, trace};
}
const plain = crossings(ordinary({api: owner}).api, ordinary({api: owner}).api,
                        ordinaryPeer({api: owner}).api);
const {callback, trace} = crossings(api, second, peer);
assert.deepEqual(plain.trace, ["call", "advance", "call"]);
assert.deepEqual(trace, plain.trace);
bad(() => callback(1), /bounce.*argument 1/);
// The last wrapper belongs to another instance. The suspended visit
// must still detect the mutation before the underlying host call.
alias._0 = null;
action = () => { alias._0 = 1; return callback(null); };
bad(() => api.visit(pair), /visit.*argument 1._1._0.*changed/);
assert.deepEqual(trace, plain.trace);
alias._0 = null;
let intercepted = 0;
const proxy = new Proxy(callback, {
  apply(fn, receiver, args) {
    intercepted++;
    return Reflect.apply(fn, receiver, args);
  },
});
assert.equal(peer.bounce(proxy)(null), null);
assert.equal(intercepted, 1);
assert.deepEqual(trace, [...plain.trace, "call"]);
const opaque = new Proxy(callback, {
  getOwnPropertyDescriptor() { throw new Error("opaque"); },
});
assert.equal(peer.bounce(opaque)(null), null);
assert.deepEqual(trace, [...plain.trace, "call", "call"]);
const stage = {advance: () => callback};
const retained = api.relay(stage);
stage.advance = 1;
bad(() => retained.advance(), /relay.*advance.*expected/);
stage.advance = retained.advance;
bad(() => retained.advance(), /relay.*cyclic/);
stage.advance = () => callback;
assert.equal(retained.advance()(null), null);

// A checked callback can change the representation of the enclosing sum.
// The caller and the callee can each retain an alias to their own value.
for (const original of [true, false]) {
  for (const tag of [true, false]) {
    const input = {_1: () => null};
    bad(() => api.passChoice(input, received => {
      const alias = original ? input : received;
      if (tag) Object.assign(alias, {_0: null});
      else Object.assign(alias, {_1: () => null});
      return null;
    }), tag ? /alternative changed/ : /_1.*changed/);
  }
}

console.log("checked");
