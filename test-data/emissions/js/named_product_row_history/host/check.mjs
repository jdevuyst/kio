import { strict as assert } from "assert";
import { create } from "../workdir/out/js/app.js";
const { api } = create();
const ada = { name: "Ada", email: "ada@example.test" };
assert.deepEqual(api.users.Contact.fields(api.users.Contact.fromFields(ada)), ada);
assert.equal(api.users_(), null);
console.log("named row module history ok");
