use contacts::ffi::exp::contacts::{bare, explicit, ignored, named};
use contacts::host::contacts::Host;

#[derive(Clone)]
struct Store;

impl Host for Store {
    type Text = String;

    fn submit(&self, _value: contacts::ffi::env::contacts::submit::Second) {}
}

#[allow(deprecated)]
fn retained_aliases_are_nameable(
    pair: contacts::ffi::env::contacts::archived::Pair<Store>,
    second: contacts::ffi::env::contacts::archived::Input2<Store>,
) -> (String, String) {
    (pair._0, second._1)
}

fn main() {
    let package = contacts::create(Store);
    let bare = bare::Input::<Store> {
        _0: "left".to_owned(),
        _1: "right".to_owned(),
    };
    assert_eq!(package.contacts.bare(bare), "left");
    assert_eq!(
        package.contacts.named(named::Pair::<Store> {
            _0: "left".to_owned(),
            _1: "right".to_owned(),
        }),
        "right"
    );
    assert_eq!(
        package.contacts.ignored(ignored::Input::<Store> {
            _0: "left".to_owned(),
            _1: "right".to_owned(),
        }),
        "left"
    );
    let second: explicit::Input2<Store> = "second".to_owned();
    assert_eq!(
        package.contacts.explicit("first".to_owned(), second),
        "second"
    );

    #[allow(deprecated)]
    let retained = retained_aliases_are_nameable(
        contacts::ffi::env::contacts::archived::Pair::<Store> {
            _0: "first".to_owned(),
            _1: "unused".to_owned(),
        },
        contacts::ffi::env::contacts::archived::Input2::<Store> {
            _0: "unused".to_owned(),
            _1: "second".to_owned(),
        },
    );
    assert_eq!(retained, ("first".to_owned(), "second".to_owned()));
    println!("Rust parameter helpers");
}
