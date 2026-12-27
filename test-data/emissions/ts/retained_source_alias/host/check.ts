import {
  create,
  type AppApply,
  type AppHost,
  type AppTypeLambda,
  type AppTypes,
  type Previous as Historical,
  type Previous_ as New,
  type Unary,
} from "../workdir/out/ts/app.js";

type Previous = AppTypes["api"]["Previous"];
type Current = AppTypes["api"]["Current"];
const old = (value: Previous): Previous => value;
const oldHost: AppHost = { api: { old } };
const current: Current = old({ _0: "left", _1: "right" });
const historical: Historical = current;
const newer: New = { _0: null };
create().api.echo(historical);
void oldHost;
void newer;

interface Pair extends AppTypeLambda<readonly [unknown, unknown]> {
  readonly type: readonly [this["arguments"][0], this["arguments"][1]];
}
type Bindings = { api: { Either: Pair } };
type Applied = AppApply<Unary<Bindings, string>, readonly [boolean]>;
const applied: Applied = ["first", true];
// @ts-expect-error the old constructor keeps both arguments in their original order
const reversed: Applied = [true, "first"];
const previousHost: AppHost<Bindings> = {
  api: {
    pass: value => {
      const wrapped: AppTypes.Api.Wrap<Bindings, Pair> = value;
      return wrapped;
    },
    higher: value => {
      const pair: readonly [string, string] = value;
      void pair;
      return null;
    },
  },
};
void applied;
void reversed;
void previousHost;
