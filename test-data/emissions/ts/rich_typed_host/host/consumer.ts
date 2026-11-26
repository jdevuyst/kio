import {
  createRichTypedHost,
  type RichTypedHostApply,
  type RichTypedHostHost,
  type RichTypedHostTypeLambda,
} from "../workdir/out/ts/rich_typed_host.js";

type NativeCallable<A, R> = (value: A) => R;
interface NativePoly<Advance extends () => unknown> {
  advance: Advance;
}
type NativeBox<A> = { readonly Box: A };
interface NativeBoxLambda extends RichTypedHostTypeLambda<readonly [unknown]> {
  readonly type: NativeBox<this["arguments"][0]>;
}
type NativeShadow<A> = {
  readonly Shadow: {
    readonly _0: A;
    readonly _1: NativePoly<<T>() => NativeCallable<T, T>>;
  };
};

interface NativeHost {
  readonly api: {
    readonly applyPoly: (f: NativePoly<<T>() => NativeCallable<T, T>>) => string;
    readonly roundHkt: <F extends RichTypedHostTypeLambda<readonly [unknown]>>(
      value: RichTypedHostApply<F, readonly [string]>,
    ) => RichTypedHostApply<F, readonly [string]>;
    readonly roundShadow: (
      value: NativeShadow<NativeBox<string>>,
    ) => NativeShadow<NativeBox<string>>;
  };
}

const nativeHost: NativeHost = {
  api: {
    applyPoly: f => f.advance<string>()("rank-N"),
    roundHkt: value => value,
    roundShadow: value => value,
  },
};

const generatedHost: RichTypedHostHost = nativeHost;
const generatedAsNative: NativeHost = generatedHost;
const pkg = createRichTypedHost(generatedHost);

if (pkg.api.poly() !== "rank-N") {
  throw new Error("rank-N host callback lost its result");
}

const boxed = pkg.api.Box.mk("hkt");
const hktRoundTrip: RichTypedHostApply<NativeBoxLambda, readonly [string]> =
  pkg.api.hkt(boxed);
if (pkg.api.Box.get(hktRoundTrip) !== "hkt") {
  throw new Error("constructor-kinded host relation lost its payload");
}
const shadow = pkg.api.Shadow.mk({
  _0: boxed,
  _1: {
    advance: <T>() => (value: T): T => value,
  },
});
const shadowPayload = pkg.api.Shadow.get(pkg.api.shadow(shadow));
if (pkg.api.Box.get(shadowPayload._0) !== "hkt") {
  throw new Error("nested generic application lost its payload");
}
if (shadowPayload._1.advance<number>()(37) !== 37) {
  throw new Error("nested rank-N payload lost its relation");
}

const packed = pkg.api.pack({ witness: "existential" });
const opened = pkg.api.Pack.get(packed).advance<string>()(
  {
    advance: <T>() => (value: T): string =>
      typeof value === "object" && value !== null ? "opened" : "wrong payload",
  },
);
if (opened !== "opened") {
  throw new Error("existential CPS projector lost its payload");
}

const recursiveBase = pkg.api.Recursive.mk({ _0: null });
const recursive = pkg.api.Recursive.mk({ _1: recursiveBase });
const recursiveView = pkg.api.Recursive.get(recursive);
if (!("_1" in recursiveView)) {
  throw new Error("recursive nominal value lost its recursive arm");
}

void generatedAsNative;
console.log("rich typed host ok");

// Both one-member values remain opaque when carried by a product or sum.
const writeOnly = pkg.api.WriteOnly.mk("write");
const readOnly = pkg.api.makeReadOnly("read");
if (pkg.api.readWriteOnly(writeOnly) !== "write" || pkg.api.ReadOnly.get(readOnly) !== "read") throw new Error("nominal operation");
const pair = pkg.api.keepMixed({ _0: writeOnly, _1: readOnly });
if (pkg.api.readWriteOnly(pair._0) !== "write" || pkg.api.ReadOnly.get(pair._1) !== "read") throw new Error("opaque row");
function checkOpaque(value: object): void {
  if (Object.keys(value).length !== 0 || "payload" in value || "value" in value) {
    throw new Error("transport exposed an own or inherited payload");
  }
}
checkOpaque(pair._0);
checkOpaque(pair._1);
const leftChoice = pkg.api.keepChoice({ _0: writeOnly });
if (!("_0" in leftChoice) || pkg.api.readWriteOnly(leftChoice._0) !== "write") throw new Error("opaque left sum");
checkOpaque(leftChoice._0);
const choice = pkg.api.keepChoice({ _1: readOnly });
if (!("_1" in choice) || pkg.api.ReadOnly.get(choice._1) !== "read") throw new Error("opaque sum");
checkOpaque(choice._1);
checkOpaque(writeOnly);
checkOpaque(readOnly);
if (false) {
  // @ts-expect-error private projector is not a public member
  pkg.api.WriteOnly.get(writeOnly);
  // @ts-expect-error private constructor is not a public member
  pkg.api.ReadOnly.mk("forge");
  // @ts-expect-error a raw value is not a minted nominal
  pkg.api.ReadOnly.get("forge");
  // @ts-expect-error hidden payload is not a public property
  readOnly.payload;
  // @ts-expect-error transported constructor-only values still hide their payload
  pair._0.payload;
  // @ts-expect-error transported projector-only values retain the private constructor
  pkg.api.ReadOnly.mk(pair._1);
}
