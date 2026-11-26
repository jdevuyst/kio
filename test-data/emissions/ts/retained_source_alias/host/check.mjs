import { createApp } from "../workdir/out/ts/app.js";
const result = createApp().api.echo({ _0: "left", _1: "right" });
if (result._0 !== "left" || result._1 !== "right") throw new Error("echo changed");
console.log("retained alias ok");
