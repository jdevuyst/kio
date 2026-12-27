import {
  asTuple3,
  create,
  fromTuple3,
  type Contact,
  type ContactData,
  type BoxedContact,
  type HostContact,
  type PairData,
  type NamedRowsApply,
  type NamedRowsTypes,
  type NamedRowsTypeLambda,
} from "../workdir/out/ts/named_rows.js";

type Box<T> = { readonly value: T; readonly same: (value: T) => T };

interface BoxLambda extends NamedRowsTypeLambda<readonly [unknown]> {
  readonly type: Box<this["arguments"][0]>;
}

interface Bindings {
  readonly contacts: { readonly Box: BoxLambda };
}

function box<T>(value: T): Box<T> {
  return { value, same: other => other };
}

const contacts = create<Bindings>().contacts;
const contact: Contact = contacts.Contact.fromFields({ name: "Ada", email: "ada@example.test" });
const boxed = box(contact);
const direct: Box<Contact> = contacts.directBox(contacts.genericBox<Contact>(boxed));
if (direct !== boxed || direct.value !== contact) throw new Error("opaque Box identity changed");
const fields: { readonly name: string; readonly email: string } = contacts.Contact.fields(contacts.echo(direct.value));
if (fields.name !== "Ada" || fields.email !== "ada@example.test") throw new Error("named contact changed");

const details: ContactData<Box<Contact>> =
  contacts.ContactData.fromFields({ name: "Ada", email: "ada@example.test", _2: boxed });
const fromWitness: NamedRowsApply<NamedRowsTypes<Bindings>["contacts"]["ContactData"], readonly [Box<Contact>]> = details;
const contents: Box<Contact> = contacts.ContactData.fields(details)._2;
if (contents !== boxed || fromWitness._1._1 !== boxed) throw new Error("generic tail changed");

const dependent: HostContact<Bindings> = contacts.HostContact.fromFields({ name: "Ada", _1: boxed });
const transitive: BoxedContact<Bindings> = contacts.keepBoxed(dependent);
if (contacts.HostContact.fields(transitive)._1 !== boxed) throw new Error("host-selected Box identity changed");

const tagged = contacts.TaggedContact.fromFields({ name: "Ada", tagged: boxed });
const tag: Box<Contact> = contacts.TaggedContact.fields(tagged).tagged;
if (tag !== boxed) throw new Error("applied nominal payload changed");
const repeated = contacts.Repeated.fromFields({ name: "one", "contacts.name": "two", _2: "three" });
const repeatedFields = contacts.Repeated.fields(repeated);
if (repeatedFields["contacts.name"] !== "two" || repeatedFields._2 !== "three") throw new Error("field key fallback changed");
const left = contacts.LeftNested.fromFields({ _0: contact, name: "second" });
if (contacts.LeftNested.fields(left)._0 !== contact) throw new Error("a left-nested field was flattened");
const packed = contacts.Packed.mk<number>(7);
const packet = contacts.Packet.fromFields({ name: "Ada", packed });
if (contacts.Packet.fields(packet).packed !== packed) throw new Error("existential carrier changed");

const readable = contacts.readable("visible");
const permissions = contacts.Permissions.fromFields({ token: "secret", readable });
const visible: string = contacts.Permissions.fields(permissions).readable;
if (visible !== "visible" || permissions._1 !== readable) throw new Error("read-only projection changed");

const step = contacts.triple(4, true, contact);
const [index, replay, tail] = asTuple3(step);
if (index !== 4 || !replay || tail !== contact || contacts.asTuple3(step) !== step) {
  throw new Error("generic tail changed");
}
const again = contacts.keepTriple(fromTuple3([index, false, tail] as const));
const changed: [number, boolean, Contact] = asTuple3(again);
if (changed[1] || changed[2] !== contact) throw new Error("product round trip changed the tail");
const last: Box<Contact> = asTuple3(details)[2];
if (last !== boxed) throw new Error("mixed product changed a host value");

if (false) {
  // @ts-expect-error The second component remains a boolean.
  const misplaced: number = replay;
  void misplaced;
  // @ts-expect-error The packer requires exactly three fields.
  fromTuple3([index, replay]);
  // @ts-expect-error A pair has no third component.
  asTuple3(contact);
  // @ts-expect-error A closed alias takes no host binding argument.
  const unnecessary: Contact<Bindings> = contact;
  // @ts-expect-error This alias reaches a host binding through HostContact.
  const missing: BoxedContact = transitive;
  void unnecessary;
  void missing;
  // @ts-expect-error A private projector keeps the token payload hidden.
  const hidden: string = contacts.Permissions.fields(permissions).token;
  // @ts-expect-error A private constructor requires an existing Readable value.
  contacts.Permissions.fromFields({ token: "secret", readable: "forged" });
  // @ts-expect-error Name and Email require strings through their public constructors.
  contacts.Contact.fromFields({ name: 12, email: "ada@example.test" });
  // @ts-expect-error An existential field requires an already packaged value.
  contacts.Packet.fromFields({ name: "Ada", packed: 7 });
  void hidden;
}

const addressBook = contacts.AddressBook.fromFields({ entry: contact, tagged: contact });
const entries = contacts.AddressBook.fields(addressBook);
if (entries.entry !== contact || entries.tagged !== contact) throw new Error("nested alias identity changed");
const archive = contacts.Archive.fromFields({ name: "Ada", packed });
if (contacts.Archive.fields(archive).packed !== packed) throw new Error("aliased private carrier changed");

const pair: PairData<Box<Contact>> = { _0: boxed, _1: boxed };
const copies = contacts.CopiesRow.fromFields({ name: "Ada", copies: pair });
if (contacts.CopiesRow.fields(copies).copies !== pair) throw new Error("nominal payload substitution changed");

console.log("named rows ok");
