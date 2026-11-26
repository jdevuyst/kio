import {
  createApp,
  type AppApply,
  type AppBind,
  type AppTypeError,
  type AppTypeLambda,
} from "../workdir/out/ts/app.js";

interface Pair extends AppTypeLambda<readonly [unknown, unknown]> {
  readonly type: readonly [this["arguments"][0], this["arguments"][1]];
}

type Bindings = { readonly api: { readonly Either: Pair } };
const api = createApp<Bindings>().api;
const input = ["left", "right"] as const;
const pair: readonly [string, string] = api.higher(input);
const fromHostBind: AppApply<AppBind<Pair, readonly [string]>, readonly [boolean]> = ["x", true];
if (pair !== input || fromHostBind[1] !== true) throw new Error("partial alias changed the host value");

type Expect<T extends true> = T;
type Check<Actual, Expected> =
  [Actual] extends [Expected] ? [Expected] extends [Actual] ? true : false : false;
type CompletePrefix = Expect<Check<
  AppBind<Pair, readonly [string, boolean]>,
  AppTypeError<"type-lambda prefix must leave at least one argument">
>>;
type BadApply = Expect<Check<
  AppApply<AppBind<Pair, readonly [string]>, readonly [boolean, number]>,
  AppTypeError<"type-lambda application has the wrong argument arity">
>>;

if (false) {
  // @ts-expect-error The checked argument fixes both host arguments to strings.
  api.higher(["left", true] as const);
}

console.log("partial alias ok");
