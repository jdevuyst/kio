import {create} from "../workdir/out/ts/probe.js";
import {create as ordinary} from "../workdir/out/ordinary/probe.js";

type Bindings = {api: {Box: {counter: number}}};
let observed = 0;
const {api} = create<Bindings>({api: {
  receive() {return null;},
  observe() {observed++; return null;},
  touch(pair) {
    pair._0.counter++;
    if (pair._0.counter === 2) pair._1._0 = false as unknown as null;
    return null;
  },
}});

function reject(action: () => void, expected: RegExp) {
  try {
    action();
  } catch (error) {
    if (error instanceof TypeError && expected.test(error.message)) return;
    throw error;
  }
  throw new Error("accepted an invalid value");
}

const wrongUnit = 1 as unknown as null;
const valid = api.grouped(null, {_0:null, _1:null});
if (valid._0 !== null || valid._1 !== null) throw new Error("wrong grouped result");
reject(() => api.grouped(wrongUnit, {_0:null, _1:null}), /grouped.*argument 1.*unit/);
reject(() => api.grouped(null, {_0:null, _1:wrongUnit}), /grouped.*argument 2\._1.*unit/);

// A JavaScript plug-in can supply a value that contradicts its .d.ts.
const plugin = (() => 3) as unknown as () => null;
reject(() => api.discard(plugin), /discard.*callback.*result.*unit/);
// The callback must return through bounce before discard sees the result.
reject(() => api.discard(api.bounce(plugin)), /bounce.*callback.*result.*unit/);
if (observed) throw new Error("continued after a bad result");
const box = {counter: 0};
const pair = {_0: box, _1: {_0: null, _1: null}};
api.visit(pair);
reject(() => api.visit(pair), /visit.*_1._0.*changed/);
if (box.counter !== 2) throw new Error("lost host effects");

// Each package owns its nominal types. Only these two operations cross.
type Callbacks = Pick<typeof api, "bounce" | "relay">;
function crossings(first: Callbacks, peer: Callbacks) {
  const trace: string[] = [];
  let callback = first.bounce(() => { trace.push("call"); return null; });
  let poly = first.relay({advance() { trace.push("advance"); return callback; }});
  for (let i = 0; i < 5000; i++) {
    const instance = i % 2 ? first : peer;
    callback = instance.bounce(callback);
    poly = instance.relay(poly);
  }
  if (callback(null) !== null || poly.advance()(null) !== null) {
    throw new Error("repeated crossings changed the result");
  }
  return trace.join(",");
}
const host = {api: {
  receive() {return null;},
  observe() {return null;},
  touch() {return null;},
}};
const plainPath: string = "../workdir/out/ordinary/probe.js?peer";
const checkedPath: string = "../workdir/out/ts/probe.js?peer";
const plainPeer: typeof import("../workdir/out/ordinary/probe.js") = await import(plainPath);
const checkedPeer: typeof import("../workdir/out/ts/probe.js") = await import(checkedPath);
const plain = crossings(ordinary<Bindings>(host).api, plainPeer.create<Bindings>(host).api);
const checked = crossings(api, checkedPeer.create<Bindings>(host).api);
if (plain !== "call,advance,call" || checked !== plain) {
  throw new Error("repeated crossings changed the calls");
}

// A checked callback can change the representation of the enclosing sum.
// The caller and the callee can each retain an alias to their own value.
for (const original of [true, false]) {
  for (const tag of [true, false]) {
    const input = {_1: () => null};
    reject(() => api.passChoice(input, received => {
      const alias = original ? input : received;
      if (tag) Object.assign(alias, {_0: null});
      else Object.assign(alias, {_1: () => null});
      return null;
    }), tag ? /alternative changed/ : /_1.*changed/);
  }
}

console.log("checked");
