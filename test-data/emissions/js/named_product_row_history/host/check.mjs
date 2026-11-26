import { strict as assert } from "assert";
import { createApp } from "../workdir/out/js/app.js";
const { api } = createApp();
const ada = { name: "Ada", email: "ada@example.test" };
assert.deepEqual(api.users.Contact.fields(api.users.Contact.fromFields(ada)), ada);
assert.equal(api.users_(), null);
console.log("named row module history ok");
