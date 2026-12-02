import { create as createAlpha } from "kio-fs";
import { create as createBeta } from "beta";
const calls = [];
const a = createAlpha({ api: { alpha: () => { calls.push("alpha:alpha"); return null; }, beta: () => { calls.push("alpha:beta"); return null; } } });
const b = createBeta({ api: { alpha: () => { calls.push("beta:alpha"); return null; }, beta: () => { calls.push("beta:beta"); return null; } } });
a.api.run();
b.api.run();
if (calls.join(",") !== "alpha:alpha,beta:beta") throw new Error("package dispatch mismatch: " + calls);
console.log("two native packages ok");
