use identity::shapes::nominal::api::Pair;
use identity::shapes::{KioNative, KioStoredValue, KioType, Product};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default)]
struct Host(Rc<RefCell<Option<KioStoredValue>>>);
impl identity::host::api::Host for Host {
    type Number = i32;
    type A = i32;
    fn save<A: KioType>(&self, value: A::Facade) {
        *self.0.borrow_mut() = Some(A::into_stored(value));
    }
    fn load<A: KioType>(&self) -> A::Facade {
        self.0
            .borrow()
            .as_ref()
            .unwrap()
            .clone()
            .assume_type::<A>()
            .unpack()
    }
}
fn main() {
    let host = Host::default();
    let package = identity::create_identity(host.clone());
    package
        .api
        .save_any::<KioNative<Pair<Host>>, _>(Pair::<Host>::mk(Product { _0: 4, _1: 9 }));
    assert_eq!(package.api.load_first_concrete(), 4);
    assert_eq!(package.api.load_first_generic(7_i32), 4);
    assert_eq!(package.api.call_first_same(Product { _0: 8, _1: 2 }), 8);
    println!("generic body preserves concrete and dependent projections");
}
