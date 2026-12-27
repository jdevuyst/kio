use std::{cell::RefCell, rc::Rc};

use identity::shapes::{KioNative, KioStoredValue, KioType, Product, nominal::api::Pair};

#[derive(Clone, Default)]
struct Host(Rc<RefCell<Option<KioStoredValue>>>);

impl identity::host::api::Host for Host {
    type Number = i32;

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
    let package = identity::create(host.clone());
    package
        .api
        .save_any::<KioNative<Product<i32, i32>>, _>(Product { _0: 4, _1: 9 });
    let first = package.api.load_product();
    let second = package.api.load_product();
    assert_eq!((first._0, first._1), (4, 9));
    assert_eq!((second._0, second._1), (4, 9));
    assert_eq!(package.api.load_product_first(), 4);
    let swapped = package.api.swapped();
    assert_eq!((swapped._0, swapped._1), (9, 4));

    type N = identity::shapes::api::Number<Host>;
    package
        .api
        .save_any::<identity::shapes::KioProduct<N, N>, _>(Product { _0: 6, _1: 11 });
    let swapped = package.api.swapped();
    assert_eq!((swapped._0, swapped._1), (11, 6));

    package
        .api
        .save_any::<KioNative<Pair<Host>>, _>(Pair::<Host>::mk(Product { _0: 5, _1: 8 }));
    assert_eq!(package.api.load_first(), 5);
    let pair = Pair::<Host>::get(package.api.load_pair());
    assert_eq!((pair._0, pair._1), (5, 8));
    assert!(host.0.borrow().is_some());
    println!("generic host storage preserved");
}
