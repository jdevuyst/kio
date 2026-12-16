import {create} from "../workdir/out/ts/probe.js";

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

// A JavaScript plug-in can supply a value that contradicts its .d.ts.
const plugin = (() => 3) as unknown as () => null;
reject(() => api.discard(plugin), /discard.*callback.*result.*unit/);
if (observed) throw new Error("continued after a bad result");
const box = {counter: 0};
const pair = {_0: box, _1: {_0: null, _1: null}};
api.visit(pair);
reject(() => api.visit(pair), /visit.*_1._0.*changed/);
if (box.counter !== 2) throw new Error("lost host effects");
// Passing the same callback back and forth must not grow its call stack.
let callsThroughHost = 0;
let callback = api.bounce(() => { callsThroughHost++; return null; });
let poly = api.relay({advance: () => callback});
for (let i = 0; i < 5000; i++) {
  callback = api.bounce(callback);
  poly = api.relay(poly);
}
if (callback(null) !== null || poly.advance()(null) !== null || callsThroughHost !== 2) {
  throw new Error("repeated crossings changed the calls");
}
console.log("checked");
