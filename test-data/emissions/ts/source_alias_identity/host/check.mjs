import { createApp } from "../workdir/out/ts/app.js";
const result = createApp().api.echo({ _0: "a", _1: "b" });
if (result._0 !== "a" || result._1 !== "b") throw new Error("alias value changed");
console.log("source aliases ok");
