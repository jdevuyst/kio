import { pathToFileURL } from "node:url";
const { createApp } = await import(pathToFileURL(process.argv[2]).href);
const child = process.argv[3];
const log = [];
let current = function first() {
  if (this !== owner) throw Error("wrong receiver for first callback");
  log.push("first");
  return null;
};
const owner = { get echo() { log.push("echo getter"); return current; } };
const api = { get [child]() { log.push("child getter"); return owner; } };
const host = { get api() { log.push("api getter"); return api; } };
const first = createApp(host);
const setup = ["api getter", "child getter", "echo getter"];
if (JSON.stringify(log) !== JSON.stringify(setup)) throw Error(`unexpected getter sequence ${log}`);
current = function second() {
  if (this !== owner) throw Error("wrong receiver for second callback");
  log.push("second");
  return null;
};
first.api.users.run();
const second = createApp(host);
second.api.users.run();
first.api.users.run();
const expected = [...setup, "first", ...setup, "second", "first"];
if (JSON.stringify(log) !== JSON.stringify(expected)) throw Error(`wrong captures ${log}`);
console.log("host paths ok");
