use identity::ffi::exp::api::identity_stage::Output as IdentityStage;
use identity::shapes::KioTypeConstructor1;
use identity::shapes::nominal::api::{Node, Receipt};
use identity::shapes::{
    KioCodec, KioEncoded, KioNative, KioProduct, KioRepresentation, KioStoredValue, KioSum,
    KioType, KioValue, Product, Sum, nominal::api::Packet,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Host(Arc<Mutex<Option<KioStoredValue>>>);

impl identity::host::api::Host for Host {
    fn save<A: KioType>(&self, value: A::Facade) {
        *self.0.lock().unwrap() = Some(A::into_stored(value));
    }

    fn load<A: KioType>(&self) -> A::Facade {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .clone()
            .assume_type::<A>()
            .unpack()
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Left(u8);
#[derive(Clone, Debug, PartialEq)]
struct Right(u8);

static DECODES: AtomicUsize = AtomicUsize::new(0);
struct Seconds;
impl KioCodec for Seconds {
    type Facade = Duration;

    fn into_stored(value: Duration) -> KioStoredValue {
        KioNative::<u64>::into_stored(value.as_secs())
    }

    fn from_stored(value: KioStoredValue) -> Duration {
        DECODES.fetch_add(1, Ordering::Relaxed);
        Duration::from_secs(value.assume_type::<KioNative<u64>>().unpack())
    }
}

#[derive(Clone)]
struct ClockConstructor;
impl KioTypeConstructor1 for ClockConstructor {
    type Apply<A: KioType> = KioEncoded<Seconds>;
}

fn forward<M: KioType, V: KioRepresentation<M>>(pkg: &identity::Package<Host>, value: V) -> V {
    pkg.api.relay::<M, V>(value)
}

fn main() {
    use identity::host::api::Host as _;

    let host = Host::default();
    let pkg = identity::create(host.clone());
    let offset = 7;
    let closure = pkg.api.relay(move |n: i32| n + offset);
    assert_eq!(closure(5), 12);
    assert_eq!(pkg.api.first(21, 30), 21);

    host.save::<KioNative<i32>>(73);
    let n: i32 = pkg.api.load_any();
    assert_eq!(n, 73);

    let seconds = Duration::from_secs(13);
    assert_eq!(pkg.api.relay(seconds), seconds);
    host.save::<KioNative<Duration>>(seconds);
    let foreign: Duration = pkg.api.load_any();
    assert_eq!(foreign, seconds);

    pkg.api.save_product(4_i32, 9_i32);
    type NativeProduct = KioProduct<KioNative<i32>, KioNative<i32>>;
    let native: Product<i32, i32> = pkg.api.load_any::<NativeProduct, _>();
    assert_eq!((native._0, native._1), (4, 9));
    println!("generic host storage preserved");

    type Pair = KioProduct<KioNative<Left>, KioNative<Right>>;
    let left = Packet::<Host>::mk::<KioNative<Left>>(Left(4));
    let right = Packet::<Host>::mk::<KioNative<Right>>(Right(9));
    let left = pkg.api.relay::<Packet<Host>, _>(left);
    pkg.api.save_hidden(left, right);
    let pair: Product<Left, Right> = pkg.api.load_any::<Pair, _>();
    assert_eq!((pair._0, pair._1), (Left(4), Right(9)));
    let pair = pkg.api.load_like::<Pair, _>(Product {
        _0: Left(0),
        _1: Right(0),
    });
    let pair = forward::<Pair, _>(&pkg, pair);
    assert_eq!((pair._0, pair._1), (Left(4), Right(9)));

    type Choice = KioSum<Pair, KioNative<i32>>;
    host.save::<Choice>(Sum::Left(Product {
        _0: Left(1),
        _1: Right(2),
    }));
    let choice: Sum<Product<Left, Right>, i32> = pkg.api.load_any::<Choice, _>();
    assert!(matches!(
        choice,
        Sum::Left(Product {
            _0: Left(1),
            _1: Right(2)
        })
    ));

    type Clock = KioEncoded<Seconds>;
    let token = Clock::into_stored(seconds);
    let previous = DECODES.load(Ordering::Relaxed);
    let held = token.assume_type::<Clock>();
    assert_eq!(DECODES.load(Ordering::Relaxed), previous);
    assert_eq!(held.unpack(), seconds);
    assert_eq!(DECODES.load(Ordering::Relaxed), previous + 1);
    host.save::<Clock>(seconds);
    let clock = pkg.api.load_any::<Clock, KioValue<_>>().unpack();
    assert_eq!(clock, seconds);
    let clock = pkg
        .api
        .load_like::<Clock, _>(KioValue::pack(Duration::ZERO))
        .unpack();
    assert_eq!(clock, seconds);
    assert_eq!(pkg.api.application::<ClockConstructor>(seconds), seconds);
    let receipt = pkg.api.relay::<Receipt<Host>, _>(pkg.api.receipt());
    pkg.api.read_receipt(receipt);
    let node = Node::<Host>::mk(Sum::Left(()));
    pkg.api.accept_row(Product {
        _0: node.clone(),
        _1: 41_i32,
    });
    let node = pkg.api.relay::<Node<Host>, _>(node);
    assert!(matches!(Node::<Host>::get(node), Sum::Left(())));
    let stage = pkg.api.relay::<IdentityStage, _>(pkg.api.identity_stage());
    assert_eq!(stage.specialize::<KioNative<i32>>().call(5), 5);
    println!("direct generic representations preserved");
}
