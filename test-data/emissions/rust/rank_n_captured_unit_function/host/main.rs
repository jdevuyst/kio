use contacts::ffi::exp::contacts::named;
use contacts::shapes::contacts::Named;
use contacts::shapes::contacts::Pair;
use contacts::shapes::contacts::PairConstructorAfter1 as PartialPair;
use contacts::shapes::contacts::Vault;
use contacts::shapes::nominal::contacts::{Mirror, Name};
use contacts::shapes::{
    KioFn0, KioFn1, KioFunction0, KioNative, KioStoredValue, KioType, KioUnit, Product,
};
use std::rc::Rc;

#[derive(Clone)]
struct Host;
#[derive(Clone)]
struct Stored(Rc<KioStoredValue>);
impl PartialEq for Stored {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl contacts::host::contacts::Host for Host {
    type Text = String;
    type Vault = Stored;
    type Pair = Stored;
}

type UnitFunction = KioFunction0<Name<Host>>;
struct Offer;
impl named::XField3Impl<named::XField3<Host>> for Offer {
    fn specialize<A: KioType>(&self) -> KioFn1<KioUnit, Name<Host>> {
        KioFn1::new(|()| Name::mk("selected".into()))
    }
}

use contacts::ffi::exp::contacts::{pair_field, relay, through};
use contacts::shapes::KioFunction1;

type Captured = KioFunction1<KioUnit, Name<Host>>;
struct KeepPair;
impl pair_field::RowField3Impl<pair_field::RowField3<Host>> for KeepPair {
    fn specialize<A: KioType>(&self) -> pair_field::RowField3Fn<Host, A> {
        pair_field::RowField3Fn::<Host, A>::new(|pair| pair)
    }
}

struct Outer;
struct Inner<X>(std::marker::PhantomData<fn(X) -> X>);

impl relay::ValueImpl<relay::Value> for Outer {
    fn specialize<X: KioType>(&self) -> relay::ValueStage2<X> {
        relay::ValueStage2::<X>::new(Inner::<X>(std::marker::PhantomData))
    }
}
impl<X: KioType> relay::ValueStage2Impl<relay::ValueStage2<X>> for Inner<X> {
    fn specialize<A: KioType>(&self) -> relay::ValueFn<X> {
        relay::ValueFn::<X>::new(|value| value)
    }
}

fn main() {
    let pkg = contacts::create_contacts(Host);
    let stored = Stored(Rc::new(UnitFunction::into_stored(
        KioFn0::new(|| Name::mk("stored".into())).into(),
    )));
    let row: Named<Host> = Product {
        _0: Name::mk("label".into()),
        _1: Product {
            _0: Vault::from_storage(stored.clone()),
            _1: named::XField3::<Host>::new(Offer),
        },
    };
    let row = pkg
        .contacts
        .generic::<UnitFunction>(pkg.contacts.named(row));
    let storage = row._1._0.into_storage();
    assert!(storage == stored);
    assert_eq!(
        Name::get(
            (*storage.0)
                .clone()
                .assume_type::<UnitFunction>()
                .unpack()
                .call(())
        ),
        "stored"
    );
    assert_eq!(
        Name::get(row._1._1.specialize::<KioNative<i32>>().call(())),
        "selected"
    );
    let pair = Product {
        _0: Name::mk("pair".into()),
        _1: Product {
            _0: Mirror::mk("constructor".into()),
            _1: pair_field::RowField3::<Host>::new(KeepPair),
        },
    };
    let pair = pkg
        .contacts
        .through::<PartialPair<Host, Captured>>(pkg.contacts.pair_field(pair));
    let apply: through::RowField3Fn<PartialPair<Host, Captured>, KioUnit> =
        pair._1._1.specialize::<KioUnit>();
    assert_eq!(Mirror::get(pair._1._0), "constructor");
    let captured = Stored(Rc::new(Captured::into_stored(KioFn1::new(|()| {
        Name::mk("captured".into())
    }))));
    let returned = apply
        .call(Pair::from_storage(captured.clone()))
        .into_storage();
    assert!(returned == captured);
    assert_eq!(
        Name::get(
            (*returned.0)
                .clone()
                .assume_type::<Captured>()
                .unpack()
                .call(())
        ),
        "captured"
    );
    let relay = pkg.contacts.relay(relay::Value::new(Outer));
    assert_eq!(
        relay
            .specialize::<KioNative<i32>>()
            .specialize::<KioUnit>()
            .call(29),
        29
    );
    let selected = relay.specialize::<UnitFunction>().specialize::<KioUnit>();
    let copied = selected.call(KioFn1::new(|()| Name::mk("nested".into())));
    assert_eq!(Name::get(copied.call(())), "nested");
    println!("both callbacks retain their calling conventions");
}
