import {
  create as createCanonicalValues,
} from "../workdir/out/js/canonical_values.js";
import { create as createForeignValues } from "../workdir/foreign/out/js/foreign_values.js";

const trace = [];
const host = {
  api: {
    pack: value => ({ value }),
    hostHold: value => (unit => {
      if (unit !== null) throw new Error("first-class Unit domain omitted");
      return value;
    }),
    mark: code => { trace.push(code); return null; },
    argument: () => { trace.push(3); return 37; },
  },
};
const pkg = createCanonicalValues(host);
const second = createCanonicalValues(host);
const separateArtifact = await import("../workdir/out/js/canonical_values.js?separate-artifact");
const separatelyLoaded = separateArtifact.create(host);
const foreign = createForeignValues({});
function check(condition, message) {
  if (!condition) throw new Error(message);
}
function checkPairThunk(make, label) {
  const input = { _0: 7, _1: true };
  const thunk = make(input);
  const first = thunk(null);
  check(first._0 === 7 && first._1 === true, `${label}: retained input value`);
  const changed = { ...first, _0: 88 };
  const next = thunk(null);
  check(changed._0 === 88 && input._0 === 7 && first._0 === 7 &&
    next._0 === 7 && next._1 === true, `${label}: independent changed copy`);
  return thunk;
}
const direct = checkPairThunk(pkg.api.pairHold, "Kio generic capture");
checkPairThunk(value => pkg.api.boxedHold(value).value, "opaque Box escape");
checkPairThunk(pkg.api.pairHostHold, "host generic retaining factory");
checkPairThunk(value => foreign.api.keep(pkg.api.pairHold(value)), "independent artifact adapter");
const atom = { count: 1 };
const atomThunk = pkg.api.atomHold(atom);
atom.count = 2;
check(atomThunk(null) === atom && atomThunk(null).count === 2, "opaque Atom identity");
const generic = pkg.api.hold(atom);
check(generic(null) === atom, "erased T retains its reference");

trace.length = 0;
check(pkg.api.invoke() === 37, "computed staged result");
check(trace.join() === "0,1,3,2", "computed type stage precedes operand and leaf");
trace.length = 0;
let poly = pkg.api.computed();
check(trace.join() === "0", "transport cannot enter a type stage");
poly = pkg.api.relay(poly);
check(trace.join() === "0", "transport cannot enter a type stage");
const firstStage = poly.advance();
const secondStage = poly.advance();
check(trace.join() === "0,1,1", "each advance executes exactly once");
check(firstStage(17) === 17 && secondStage(19) === 19, "staged leaves");
check(trace.join() === "0,1,1,2,2", "one leaf call per invocation");

let crossedCalls = 0;
const retainedPair = { _0: 23, _1: true };
let crossed = (unit => {
  check(unit === null, "cross-package Unit domain");
  crossedCalls++;
  return retainedPair;
});
for (let i = 0; i < 20000; i++) {
  crossed = pkg.api.keepThunk(foreign.api.keep(crossed));
}
const crossedFirst = crossed(null);
const changedCrossed = { ...crossedFirst, _0: 91 };
const crossedSecond = crossed(null);
check(crossedCalls === 2 && crossedSecond._0 === 23 && crossedSecond._1 === true &&
  changedCrossed._0 === 91 && crossedFirst._0 === 23 && retainedPair._0 === 23,
  "alternating concrete exports preserve shared values and one leaf call");

trace.length = 0;
const observer = pkg.api.boxedObserver().value;
const local = pkg.api.makeSeal(5);
check(observer(local) === local && trace.join() === "7", "local nominal callable result");
trace.length = 0;
check(pkg.api.readSeal(second.api.makeSeal(5)) === 5,
  "same-artifact instances exchange private nominal values");
for (const invalid of [separatelyLoaded.api.makeSeal(5), Object.freeze(Object.create(null))]) {
  let rejected = false;
  try { pkg.api.readSeal(invalid); } catch (error) {
    if (!(error instanceof TypeError)) throw error;
    rejected = true;
  }
  check(rejected && trace.length === 0,
    "separate-artifact and forged handles cannot open private payloads");
}

// The row and choice transport opaque components without granting their hidden operations.
const writeOnly = pkg.api.WriteOnly.mk(31);
const readOnly = pkg.api.makeReadOnly(47);
check(pkg.api.readWriteOnly(writeOnly) === 31 && pkg.api.ReadOnly.get(readOnly) === 47, "permitted nominal operations");
check(pkg.api.WriteOnly.get === undefined && pkg.api.ReadOnly.mk === undefined, "hidden member is absent");
function checkOpaque(value) {
  check(Reflect.ownKeys(value).length === 0 && !("payload" in value) && !("value" in value),
    "ordinary handle exposes no own or inherited payload field");
}
for (const value of [writeOnly, readOnly]) checkOpaque(value);
const mixed = pkg.api.keepMixed({ _0: writeOnly, _1: readOnly });
check(pkg.api.readWriteOnly(mixed._0) === 31 && pkg.api.ReadOnly.get(mixed._1) === 47, "mixed row retains opaque values");
checkOpaque(mixed._0);
checkOpaque(mixed._1);
for (const [choice, read] of [[{ _0: writeOnly }, x => pkg.api.readWriteOnly(x._0)], [{ _1: readOnly }, x => pkg.api.ReadOnly.get(x._1)]]) {
  const returned = pkg.api.keepChoice(choice);
  check(read(returned) > 0, "sum retains opaque selected value");
  checkOpaque("_0" in returned ? returned._0 : returned._1);
}
for (const invalid of [31, { _0: 31 }]) {
  try { pkg.api.ReadOnly.get(invalid); throw new Error("raw value forged a private constructor"); }
  catch (error) { if (!(error instanceof TypeError)) throw error; }
}

console.log("canonical callable values preserved");
