use contacts::host::contacts::Host;
use contacts::shapes::contacts::Clone as CloneRow;
use contacts::shapes::contacts::{
    Contact, ContactFields, ContactFields_, Person, PersonFields, Poly, PolyFields, PolyFields_,
    Restricted, RestrictedFields, WithNote, WithNoteFields, WithValue, WithValueFields,
};
use contacts::shapes::directory::{Copy, CopyFields};
use contacts::shapes::nominal::contacts::{
    Archive, ContactId, Email, Name, NotFound, ReadOnly, WriteOnly,
};
use contacts::shapes::{
    KioNative, KioProduct, KioType, KioTypeConstructor1, KioUnit, Product, Sum,
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone)]
struct Store;

impl Host for Store {
    type Text = String;

    fn lookup(&self, id: ContactId<Self>) -> Sum<Contact<Self>, NotFound<Self>> {
        if ContactId::get(id) == "1" {
            Sum::Left(
                ContactFields {
                    name: "Ada".to_owned(),
                    email: "ada@example.test".to_owned(),
                }
                .into(),
            )
        } else {
            Sum::Right(NotFound::mk(()))
        }
    }
}

#[derive(Clone)]
struct AsContact;

impl KioTypeConstructor1 for AsContact {
    type Apply<A: KioType> = KioProduct<Name<Store>, Email<Store>>;
}

#[derive(PartialEq)]
struct TrackedText(String);

static CLONES: AtomicUsize = AtomicUsize::new(0);

impl Clone for TrackedText {
    fn clone(&self) -> Self {
        CLONES.fetch_add(1, Ordering::SeqCst);
        Self(self.0.clone())
    }
}

impl From<String> for TrackedText {
    fn from(text: String) -> Self {
        Self(text)
    }
}

#[derive(Clone)]
struct TrackedStore;

impl Host for TrackedStore {
    type Text = TrackedText;

    fn lookup(&self, _: ContactId<Self>) -> Sum<Contact<Self>, NotFound<Self>> {
        Sum::Right(NotFound::mk(()))
    }
}

fn main() {
    let pkg = contacts::create(Store);
    let Sum::Left(contact) = pkg.contacts.find_contact(ContactId::mk("1".into())) else {
        panic!("contact missing")
    };
    let with_value: WithValue<Store, AsContact, KioUnit> = WithValueFields {
        name: "Stored".to_owned(),
        _1: contact,
    }
    .into();
    let WithValueFields { name, _1: contact }: WithValueFields<String, Contact<Store>> = pkg
        .contacts
        .keep_value::<AsContact, KioUnit>(with_value)
        .into();
    assert_eq!(name, "Stored");
    let historical_view_collision: ContactFields_<Store> =
        pkg.contacts.keep::<AsContact, KioUnit>(contact);
    let clone_named_row: CloneRow<Store> = historical_view_collision;
    let copied: Copy<Store> = clone_named_row;
    let view: CopyFields<Name<Store>, Email<Store>> = copied.into();
    let person: Person<Store> = view.into();
    let PersonFields { name, email }: PersonFields<Name<Store>, Email<Store>> = person.into();
    let poly: Poly<Store> = pkg.contacts.make_poly();
    let fields: PolyFields<String, _> = poly.into();
    let peer: PolyFields_<Store> = fields.into();
    let PolyFields {
        name: poly_name,
        _1: callback,
    }: PolyFields<String, _> = peer.into();
    assert_eq!(poly_name, "Polymorphic");
    callback.specialize::<KioUnit>().call(());

    let contact: Contact<Store> = ContactFields {
        name: Name::get(name),
        email,
    }
    .into();
    let contact = Archive::get(Archive::mk(contact));
    let peer: Person<Store> = pkg.contacts.use_peers(contact.clone(), contact);
    let anonymous_tail = Product { _0: (), _1: peer };
    let returned = pkg.contacts.keep_tail(anonymous_tail);
    let ((), contact) = returned.into();
    let ContactFields { name, email }: ContactFields<String, String> = contact.into();
    assert_eq!(name, "Ada");
    assert_eq!(email, "ada@example.test");

    let nested: WithNote<Store, Contact<Store>> = WithNoteFields {
        name: "Outer".to_owned(),
        _1: ContactFields { name, email }.into(),
    }
    .into();
    let nested: WithNoteFields<String, Person<Store>> = pkg.contacts.keep_nested(nested).into();
    assert_eq!(nested.name, "Outer");
    let got: PersonFields<String, String> = nested._1.into();
    assert_eq!(got.email, "ada@example.test");

    let with_note: WithNote<Store, i32> = WithNoteFields {
        name: "Ada".to_owned(),
        _1: 42,
    }
    .into();
    let note: WithNoteFields<String, i32> =
        pkg.contacts.keep_note::<KioNative<i32>>(with_note).into();
    assert_eq!((note.name.as_str(), note._1), ("Ada", 42));

    let stored: Restricted<Store> = RestrictedFields {
        write_only: WriteOnly::mk("write".into()),
        read_only: pkg.contacts.make_read_only("read".into()),
    }
    .into();
    let RestrictedFields {
        write_only: _,
        read_only,
    } = {
        let (write, read) = pkg.contacts.keep_restricted(stored).into();
        let row: Restricted<Store> = (write, read).into();
        row.into()
    };
    assert_eq!(ReadOnly::get(read_only), "read");

    let tracked: Contact<TrackedStore> = ContactFields {
        name: Name::mk(TrackedText("name".to_owned())),
        email: Email::mk(TrackedText("email".to_owned())),
    }
    .into();
    let ContactFields { name, email: _ }: ContactFields<Name<TrackedStore>, Email<TrackedStore>> =
        tracked.into();
    assert_eq!(CLONES.load(Ordering::SeqCst), 0);
    assert_eq!(Name::get(name).0, "name");
    assert_eq!(CLONES.load(Ordering::SeqCst), 1);
    let value = TrackedText("borrowed".to_owned());
    let product = Product::from(((), value));
    let (_, borrowed) = (&product).into();
    assert_eq!(borrowed.0, "borrowed");
    let (_, moved) = product.into();
    assert_eq!(moved.0, "borrowed");
    assert_eq!(CLONES.load(Ordering::SeqCst), 1);
    println!("named row views preserve the canonical product");
}
