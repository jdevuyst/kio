use collision::shapes::api::Box as HostBox;
use collision::shapes::{KioNative, KioStoredValue, KioValue};
use std::rc::Rc;

#[derive(Clone)]
struct BoxStorage(Rc<KioStoredValue>);
impl PartialEq for BoxStorage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
#[derive(Clone)]
struct Host;
impl collision::host::api::Host for Host {
    type Box = BoxStorage;
    type BoxStorage = i32;
}
fn main() {
    let pkg = collision::create_collision(Host);
    let value = HostBox::<Host, KioNative<i32>>::from_storage(BoxStorage(Rc::new(
        KioValue::<KioNative<i32>>::pack(42).into_stored(),
    )));
    let value = pkg.api.keep_box::<KioNative<i32>>(value);
    let stored = value.into_storage();
    let result = Rc::as_ref(&stored.0)
        .clone()
        .assume_type::<KioNative<i32>>()
        .unpack();
    assert_eq!(result, 42);
    assert_eq!(pkg.api.keep_storage(17), 17);
    println!("storage slots remain distinct");
}
