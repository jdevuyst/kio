import { createApp, type AppApply, type AppTypeError, type AppTypeLambda, type AppTypes } from "../workdir/out/ts/app.js";

const left: AppTypes["api"]["A"] = { _0: "a", _1: "b" };
const right: AppTypes["api"]["B"] = left;
const result: AppTypes["api"]["B"] = createApp().api.echo(right);
const pair: AppApply<AppTypes["api"]["Pair"], readonly [string]> = result;
void pair;

type Check<Actual, Expected> =
  [Actual] extends [Expected] ? [Expected] extends [Actual] ? true : false : false;
type Assert<Value extends true> = Value;

interface Empty extends AppTypeLambda<readonly [unknown]> {
  readonly type: never;
}
interface Missing extends AppTypeLambda<readonly [unknown]> {}

type EmptyFromHost = Assert<Check<AppApply<Empty, readonly [string]>, never>>;
type EmptyFromAlias = Assert<Check<AppApply<AppTypes["api"]["Impossible"], readonly [string]>, never>>;
type EmptyFromSubstitution = Assert<Check<AppApply<AppTypes["api"]["Identity"], readonly [never]>, never>>;
type MissingStillRejected = Assert<Check<AppApply<Missing, readonly [string]>, AppTypeError<"type lambda has no concrete result">>>;
type InvalidStillRejected = Assert<Check<AppApply<never, readonly [string]>, AppTypeError<"cannot apply never as a type lambda">>>;
