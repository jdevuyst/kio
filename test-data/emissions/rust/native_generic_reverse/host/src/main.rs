use std::{cell::RefCell, rc::Rc};

use identity::shapes::{KioNative, KioProduct, KioStoredValue, KioType, Product};

#[derive(Clone, Default)]
struct Host(Rc<RefCell<Option<KioStoredValue>>>);

impl identity::host::api::Host for Host {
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
    package.api.save_product(4_i32, 9_i32);
    type Pair = KioProduct<KioNative<i32>, KioNative<i32>>;
    let pair: Product<i32, i32> = package.api.load_any::<Pair, _>();
    assert_eq!((pair._0, pair._1), (4, 9));
    println!("generic host storage preserved");
}
