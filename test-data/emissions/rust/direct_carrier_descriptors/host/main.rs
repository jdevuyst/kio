use direct_carrier::host::api::Host as ApiHost;
use direct_carrier::shapes::api::Box as HostBox;
use direct_carrier::shapes::nominal::api::Pair;
#[allow(deprecated)]
use direct_carrier::shapes::nominal::api::Token;
use direct_carrier::shapes::{KioNative, KioType, KioUnit, KioValue, Product};
#[derive(Clone)]
struct Host;
#[allow(deprecated)]
impl ApiHost for Host {
    type Box = std::rc::Rc<i32>;
    fn old(&self, _: Token<Self, KioUnit>) {}
}
#[allow(deprecated)]
fn main() {
    fn descriptor<T: KioType>() {}
    descriptor::<Token<Host, KioUnit>>();
    let package = direct_carrier::create_direct_carrier(Host);
    assert_eq!(package.api.identity(42_i32), 42);
    let f = package.api.identity(|x: i32| x + 1);
    assert_eq!(f(41), 42);
    type P = Pair<Host, KioNative<i32>>;
    let pair = P::mk(Product { _0: 20, _1: 22 });
    let pair = package.api.identity::<P, _>(pair);
    let pair = KioValue::<P>::pack(pair).unpack();
    let fields = P::get(pair);
    assert_eq!(fields._0 + fields._1, 42);
    type B = HostBox<Host, KioNative<i32>>;
    let storage = std::rc::Rc::new(42);
    let b = package
        .api
        .identity::<B, _>(B::from_storage(storage.clone()));
    let b = KioValue::<B>::pack(b).unpack();
    assert!(std::rc::Rc::ptr_eq(&storage, &b.into_storage()));
    println!("direct descriptors preserve values");
}
