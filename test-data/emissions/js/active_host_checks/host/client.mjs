import assert from "node:assert/strict";
import { create } from "../workdir/out/js/probe.js";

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
const box = {};
const pair = {_0: box, _1: {_0: null, _1: null}};
const alias = pair._1;
function bad(fn, fragment) {
  assert.throws(fn, e => e instanceof TypeError && e.message.includes("Kio host check") && fragment.test(e.message));
}
bad(() => create({api: {...owner, touch: true}}), /touch.*expected a host function/);
assert.equal(api.real(0.1), 0.1);
bad(() => api.real(2 ** 128), /real.*argument 1.*f32/);
bad(() => api.discard(() => 42), /discard.*callback.*result.*unit/);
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
// Passing the same callback back and forth must not grow its call stack.
let callsThroughHost = 0;
let callback = api.bounce(() => { callsThroughHost++; return null; });
let poly = api.relay({advance: () => callback});
for (let i = 0; i < 5000; i++) {
  const instance = i % 2 ? api : second;
  callback = instance.bounce(callback);
  poly = instance.relay(poly);
}
if (callback(null) !== null || poly.advance()(null) !== null || callsThroughHost !== 2) {
  throw new Error("repeated crossings changed the calls");
}
bad(() => callback(1), /bounce.*argument 1/);
const stage = {advance: () => callback};
const retained = api.relay(stage);
stage.advance = 1;
bad(() => retained.advance(), /relay.*advance.*expected/);
stage.advance = retained.advance;
bad(() => retained.advance(), /relay.*cyclic/);
stage.advance = () => callback;
assert.equal(retained.advance()(null), null);
console.log("checked");
