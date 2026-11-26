use contacts::host::contacts::Host;
use contacts::shapes::contacts::{
    Contact, ContactFields, LookupFields, LookupFields_, LookupResult, LookupResultFields, Outcome,
};
use contacts::shapes::nominal::contacts::{ContactId, Email, Name, NotFound};
use contacts::shapes::{KioNative, KioProduct, KioSum, KioType, KioTypeConstructor1, Sum};

#[derive(Clone)]
struct Store;

impl Host for Store {
    type Text = String;

    fn lookup(&self, id: ContactId<Self>) -> LookupResult<Self> {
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
struct ContactOutcome;

impl KioTypeConstructor1 for ContactOutcome {
    type Apply<A: KioType> = KioSum<KioProduct<Name<Store>, Email<Store>>, A>;
}

fn main() {
    let pkg = contacts::create_contacts(Store);
    let named = pkg.contacts.find_contact(ContactId::mk("1".into()));
    let named: LookupResult<Store> = pkg.directory.roundtrip(named);
    let anonymous: Sum<Contact<Store>, NotFound<Store>> = pkg.contacts.anonymous(named);
    let Sum::Left(contact) = anonymous else {
        panic!("contact missing")
    };
    let LookupFields { name, email }: LookupFields<String, String> = contact.into();
    assert_eq!((name.as_str(), email.as_str()), ("Ada", "ada@example.test"));
    let missing: LookupResultFields<Store> = pkg.contacts.find_contact(ContactId::mk("0".into()));
    assert!(matches!(missing, Sum::Right(_)));
    let collision: LookupFields_<Store> = Sum::Left(Name::mk("distinct".to_owned()));
    let Sum::Left(name) = collision else {
        panic!("name missing")
    };
    assert_eq!(Name::get(name), "distinct");
    let generic: Outcome<Store, i32> = pkg.contacts.forward::<KioNative<i32>>(Sum::Right(42));
    let through_constructor = pkg.contacts.keep::<ContactOutcome, KioNative<i32>>(generic);
    let Sum::Right(value) = through_constructor else {
        panic!("value missing")
    };
    assert_eq!(value, 42);
    println!("source sum aliases preserve native representation");
}
