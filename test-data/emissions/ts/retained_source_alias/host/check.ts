import {
  createApp,
  type AppHost,
  type AppTypes,
  type Previous as Historical,
  type Previous_ as New,
} from "../workdir/out/ts/app.js";

type Previous = AppTypes["api"]["Previous"];
type Current = AppTypes["api"]["Current"];
const old = (value: Previous): Previous => value;
const oldHost: AppHost = { api: { old } };
const current: Current = old({ _0: "left", _1: "right" });
const historical: Historical = current;
const newer: New = { _0: null };
createApp().api.echo(historical);
void oldHost;
void newer;
