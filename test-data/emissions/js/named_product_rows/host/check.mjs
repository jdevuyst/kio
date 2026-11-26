import { strict as assert } from "assert";
import { createNamedRows } from "../workdir/out/js/named_rows.js";

const contacts = createNamedRows().contacts;
const contact = contacts.Contact.fromFields({ name: "Ada", email: "ada@example.test" });
assert.deepEqual(contacts.echo(contact), { _0: { Name: "Ada" }, _1: { Email: "ada@example.test" } });
assert.deepEqual(contacts.Contact.fields(contact), { name: "Ada", email: "ada@example.test" });

const box = { value: contact };
assert.equal(contacts.directBox(contacts.genericBox(box)), box);
assert.equal(box.value, contact);

const data = contacts.ContactData.fromFields({ name: "Ada", email: "ada@example.test", _2: box });
assert.equal(contacts.ContactData.fields(data)._2, box);
assert.equal(data._1._1, box);

const tagged = contacts.TaggedContact.fromFields({ name: "Ada", tagged: box });
assert.equal(contacts.TaggedContact.fields(tagged).tagged, box);
const repeated = contacts.Repeated.fromFields({ name: "one", "contacts.name": "two", _2: "three" });
assert.deepEqual(contacts.Repeated.fields(repeated), { name: "one", "contacts.name": "two", _2: "three" });
const left = contacts.LeftNested.fromFields({ _0: contact, name: "second" });
assert.equal(contacts.LeftNested.fields(left)._0, contact);
const packed = contacts.Packed.mk(7);
const packet = contacts.Packet.fromFields({ name: "Ada", packed });
assert.equal(contacts.Packet.fields(packet).packed, packed);

const readable = contacts.readable("visible");
const permissions = contacts.Permissions.fromFields({ token: "secret", readable });
const fields = contacts.Permissions.fields(permissions);
assert.equal(fields.token, permissions._0);
assert.equal(permissions._1, readable);
assert.equal(fields.readable, "visible");
assert.notEqual(fields.token, "secret");

console.log("named rows ok");
