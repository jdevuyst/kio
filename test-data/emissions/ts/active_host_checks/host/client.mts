import {create} from "../workdir/out/ts/probe.js";
import {create as ordinary} from "../workdir/out/ordinary/probe.js";

type Bindings = {api: {Box: {counter: number}}};
const leaf = {mark: () => null};
const branch = {one: leaf, two: leaf};
let observed = 0;
const {api} = create<Bindings>({api: {
  branch,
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
  const observed: string[] = [];
  const proxy = new Proxy((_value: null): null => null, {
    getOwnPropertyDescriptor(target, key) {
      observed.push("inspect");
      return Reflect.getOwnPropertyDescriptor(target, key);
    },
    apply(target, receiver, args) {
      observed.push("call");
      return Reflect.apply(target, receiver, args);
    },
  });
  peer.bounce(first.bounce(proxy))(null);
  if (observed.join(",") !== "call") throw new Error("callback operations: " + observed);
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
  branch,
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

let roots = 0;
let branches = 0;
const providerCalls: string[] = [];
const providers = {
  get api() {
    const root = ++roots;
    return {
      ...host.api,
      root,
      observe() { providerCalls.push("api" + this.root); return null; },
      get branch() {
        const id = ++branches;
        return {
          one: {id, mark() { providerCalls.push("one" + this.id); return null; }},
          two: {id, mark() { providerCalls.push("two" + this.id); return null; }},
        };
      },
    };
  },
};
const left = ordinary<Bindings>(providers).api;
const right = create<Bindings>(providers).api;
for (const client of [left, right, left]) {
  client.ping();
  client.branch.one.run();
  client.branch.two.run();
}
if (roots !== 2 || branches !== 2 ||
    providerCalls.join() !== "api1,one1,two1,api2,one2,two2,api1,one1,two1") {
  throw new Error("repeated provider lookup or lost receiver " + providerCalls);
}

const rowInput = {mark: null, visible: {_0: null, _1: null}, _2: null};
const ordinaryApi = ordinary<Bindings>(host).api;
for (const client of [ordinaryApi, api]) {
  const row = client.Row.fromFields(rowInput);
  const fields = client.Row.fields(row);
  if (client.Mark.get(row._0) !== null || fields.mark !== null ||
      fields.visible._0 !== null || fields.visible._1 !== null || fields._2 !== null) {
    throw new Error("wrong named or positional field");
  }
  if (client.Data.fields(client.Data.fromFields({mark: null, _1: box}))._1 !== box) {
    throw new Error("lost generic field");
  }
  if (client.Counter.fromFields({mark: null, _1: 127})._1 !== 127) throw new Error("wrong count");
}
const ordinaryEvent = ordinaryApi.Event.fields(
  ordinaryApi.Event.fromFields({sink: null, source: ordinaryApi.stored(null), _2: x => x}));
const checkedEvent = api.Event.fields(
  api.Event.fromFields({sink: null, source: api.stored(null), _2: x => x}));
if (ordinaryApi.readSink(ordinaryEvent.sink) !== null || api.readSink(checkedEvent.sink) !== null ||
    ordinaryEvent.source !== null || checkedEvent.source !== null ||
    ordinaryEvent._2(null) !== null || checkedEvent._2(null) !== null) {
  throw new Error("wrong member capability or callback");
}
const checkedRow = api.Row.fromFields(rowInput);
reject(() => api.Row.fromFields({...rowInput, mark: wrongUnit}), /Row\.fromFields.*argument 1\.mark.*unit/);
reject(() => api.Row.fromFields({...rowInput, _2: wrongUnit}), /Row\.fromFields.*argument 1\._2.*unit/);
reject(() => api.Row.fields({...checkedRow, _1: {...checkedRow._1, _1: wrongUnit}}),
    /Row\.fields.*argument 1\._1\._1.*unit/);
reject(() => api.Data.fromFields({mark: null} as never), /Data\.fromFields.*argument 1\._1.*missing/);
reject(() => api.Data.fields({_0: checkedRow._0} as never), /Data\.fields.*argument 1\._1.*missing/);
reject(() => api.Counter.fromFields({mark: null, _1: 128}), /Counter\.fromFields.*argument 1\._1.*i8/);
const eventInput = {sink: null, source: api.stored(null), _2: () => wrongUnit};
reject(() => api.Event.fromFields({...eventInput, sink: wrongUnit}), /Event\.fromFields.*argument 1\.sink.*unit/);
reject(() => api.Event.fromFields({...eventInput, source: {} as never}), /Event\.fromFields.*argument 1\.source.*Source/);
reject(() => api.Event.fields(api.Event.fromFields({...eventInput, source: api.stored(wrongUnit)})),
    /Event\.fields.*result\.source.*unit/);
const savedEvent = api.Event.fields(api.Event.fromFields(eventInput));
reject(() => savedEvent._2(null), /Event\.fromFields.*argument 1\._2.*callback.*result.*unit/);
reject(() => savedEvent._2(wrongUnit), /Event\.fields.*result\._2.*callback.*argument 1.*unit/);

const peerRow = create<Bindings>(host).peer.Row;
const peerInput = {mark: {_0: null, _1: null}, _1: null};
if (peerRow.fields(peerRow.fromFields(peerInput)).mark._0 !== null) throw new Error("wrong peer payload");
reject(() => peerRow.fromFields({...peerInput, mark: null as unknown as typeof peerInput.mark}), /peer\.Row\.fromFields.*argument 1\.mark.*missing/);

console.log("checked");
