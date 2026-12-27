import {
  create, type ExposureHost, type ExposureTypeLambda, type ExposureTypes,
} from "../workdir/out/ts/exposure.js";

interface Box extends ExposureTypeLambda<readonly [unknown]> {
  readonly type: readonly [this["arguments"][0]];
}
export type Bindings = { api: { Box: Box } };
type Catalogue = ExposureTypes<Bindings>;
const host: ExposureHost<Bindings> = { api: { read: () => "hello" } };

export const pkg = create(host);
export const token = pkg.api.Token.mk();
export const wrapped = pkg.api.Wrapped.mk("hello");
export const applied = pkg.api.Applied.mk<Box>(["hello"]);
export const owner = pkg.api.Other.mk();
export const other = pkg.api.other.Token.mk();
export const envelope = pkg.api.Envelope.mk({ _0: 1, _1: "hello" });
export const recursive = pkg.api.Recursive.mk({ _0: null });
export const alias = pkg.api.label("hello");
export const secret = pkg.api.closed("hello");
export const pair = pkg.api.both();
export const callback = pkg.api.makeF();
export const boxed = pkg.api.application([wrapped]);

export function keep(value: Catalogue["api"]["Root"]) {
  return pkg.api.Root.get(pkg.api.keep(value));
}

export function constructorTypes(types: Catalogue) {
  const { Wrapped, Alias, Pair } = types.api;
  return { Wrapped, Alias, Pair };
}

export function wrap<T>(value: T) {
  return pkg.api.Wrapped.mk(value);
}
