use contacts::ffi::exp::contacts::{
    named_row, open_deep as deep, pass_one as one, pick_grouped as grouped, pick_split as split,
};
use contacts::shapes::contacts::Vault;
use contacts::shapes::contacts::VaultConstructor as VaultCtor;
use contacts::shapes::contacts::{DeepVault, ReturnsName, WithPoly, WithPolyFields};
use contacts::shapes::nominal::contacts::Name;
use contacts::shapes::{
    KioCodec, KioEncoded, KioFn1, KioNative, KioProduct, KioStoredValue, KioType,
    KioTypeConstructor1, Product,
};
use std::marker::PhantomData;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone)]
struct Host;

#[derive(Clone)]
struct Storage(Arc<Mutex<Option<KioStoredValue>>>);

impl PartialEq for Storage {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl contacts::host::contacts::Host for Host {
    type Text = String;
    type Vault = Storage;
    type Pair = Storage;
}

#[derive(Clone)]
struct Optional;

struct OptionalCodec<A>(PhantomData<fn(A) -> A>);

impl<A: KioType> KioCodec for OptionalCodec<A> {
    type Facade = Option<A::Facade>;

    fn into_stored(value: Self::Facade) -> KioStoredValue {
        let inner = value.map(A::into_stored);
        KioNative::<Option<KioStoredValue>>::into_stored(inner)
    }

    fn from_stored(value: KioStoredValue) -> Self::Facade {
        value
            .assume_type::<KioNative<Option<KioStoredValue>>>()
            .unpack()
            .map(|token| token.assume_type::<A>().unpack())
    }
}

impl KioTypeConstructor1 for Optional {
    type Apply<A: KioType> = KioEncoded<OptionalCodec<A>>;
}

type V = VaultCtor<Host>;
type I = KioNative<i32>;
type Element<A> = <Optional as KioTypeConstructor1>::Apply<A>;

fn storage<A: KioType>(value: A::Facade) -> Storage {
    Storage(Arc::new(Mutex::new(Some(A::into_stored(value)))))
}

fn read<A: KioType>(value: &Storage) -> A::Facade {
    value
        .0
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .clone()
        .assume_type::<A>()
        .unpack()
}

struct Inspect;

impl deep::XField2Impl<deep::XField2<V, Optional>> for Inspect {
    fn specialize<A: KioType>(&self) -> KioFn1<Vault<Host, Element<A>>, Vault<Host, Element<A>>> {
        KioFn1::new(|vault: Vault<Host, Element<A>>| {
            let store = vault.storage();
            let item = read::<Element<A>>(&store);
            assert!(item.is_some());
            *store.0.lock().unwrap() = Some(Element::<A>::into_stored(item));
            vault
        })
    }
}

impl deep::XField2Impl<deep::XField2<V, V>> for Inspect {
    fn specialize<A: KioType>(
        &self,
    ) -> KioFn1<Vault<Host, Vault<Host, A>>, Vault<Host, Vault<Host, A>>> {
        KioFn1::new(|vault: Vault<Host, Vault<Host, A>>| {
            let child = read::<Vault<Host, A>>(&vault.storage());
            let store = child.storage();
            let item = read::<A>(&store);
            *store.0.lock().unwrap() = Some(A::into_stored(item));
            vault
        })
    }
}

struct Identity(Arc<AtomicUsize>);
impl one::RowField2Impl<one::RowField2> for Identity {
    fn specialize<A: KioType>(&self) -> KioFn1<A, A> {
        self.0.fetch_add(1, Ordering::SeqCst);
        KioFn1::new(|x| x)
    }
}

struct GiveName(Name<Host>);
impl named_row::RowField2Impl<named_row::RowField2<Host>> for GiveName {
    fn specialize<A: KioType>(&self) -> KioFn1<A, Name<Host>> {
        let name = self.0.clone();
        KioFn1::new(move |_| name.clone())
    }
}

type PairHead = contacts::shapes::contacts::PairConstructor<Host>;
type PairTail = contacts::shapes::contacts::PairConstructorAfter1<Host, Name<Host>>;
type Pair<A> = contacts::shapes::contacts::Pair<Host, Name<Host>, A>;
use contacts::ffi::exp::contacts::through;

struct KeepPair;
impl through::RowField2Impl<through::RowField2<PairTail>> for KeepPair {
    fn specialize<A: KioType>(&self) -> KioFn1<Pair<A>, Pair<A>> {
        KioFn1::new(|pair| pair)
    }
}

use contacts::ffi::exp::contacts::unit_domain as unit;
use contacts::shapes::KioUnit;
use contacts::shapes::contacts::UnitDomain;

struct UnitAction;
impl unit::RowField2Impl<unit::RowField2<Host>> for UnitAction {
    fn specialize<A: KioType>(&self) -> KioFn1<KioUnit, Name<Host>> {
        KioFn1::new(|()| Name::mk("from Rust".into()))
    }
}

fn main() {
    let pkg = contacts::create_contacts(Host);
    let calls = Arc::new(AtomicUsize::new(0));
    let row: WithPoly<Host> = WithPolyFields {
        name: "Ada".to_owned(),
        _1: one::RowField2::new(Identity(calls.clone())),
    }
    .into();
    let row = pkg.contacts.pass_two(pkg.contacts.pass_one(row));
    let view: WithPolyFields<String, _> = row.into();
    assert_eq!(view.name, "Ada");
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(view._1.specialize::<I>().call(17), 17);
    assert_eq!(
        view._1.specialize::<KioNative<String>>().call("yes".into()),
        "yes"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let row: ReturnsName<Host> = Product {
        _0: Name::mk("label".into()),
        _1: named_row::RowField2::new(GiveName(Name::mk("returned".into()))),
    };
    let row = pkg
        .contacts
        .named_row(pkg.contacts.open_row::<Name<Host>>(row));
    assert_eq!(Name::get(row._1.specialize::<I>().call(0)), "returned");

    let row: DeepVault<Host> = Product {
        _0: Name::mk("vault".into()),
        _1: deep::XField2::<V, V>::new(Inspect),
    };
    let row = pkg.contacts.named(pkg.contacts.open_deep::<V, V>(row));
    type Row = KioProduct<Name<Host>, deep::XField2<V, V>>;
    let boxed = storage::<Row>(row);
    let vault = Vault::<Host, Row>::from_storage(boxed.clone());
    assert!(
        pkg.contacts
            .named_box(pkg.contacts.open_box::<V, V>(vault))
            .into_storage()
            == boxed
    );
    let row = read::<Row>(&boxed);
    let scalar = storage::<I>(29);
    let child = storage::<Vault<Host, I>>(Vault::from_storage(scalar.clone()));
    let parent = Vault::<Host, Vault<Host, I>>::from_storage(child.clone());
    assert!(row._1.specialize::<I>().call(parent.clone()).into_storage() == child);
    assert!(pkg.contacts.named_select::<I>(row, parent).into_storage() == child);
    assert!(read::<Vault<Host, I>>(&child).into_storage() == scalar);
    assert_eq!(read::<I>(&scalar), 29);

    let row = Product {
        _0: Name::mk("optional".into()),
        _1: deep::XField2::<V, Optional>::new(Inspect),
    };
    let row = pkg.contacts.open_deep::<V, Optional>(row);
    let item = storage::<Element<I>>(Some(41));
    assert!(
        row._1
            .specialize::<I>()
            .call(Vault::from_storage(item.clone()))
            .into_storage()
            == item
    );
    let opaque = Vault::<Host, Element<I>>::from_storage(item.clone());
    let result = pkg.contacts.select::<V, Optional, I>(row, opaque);
    assert!(result.into_storage() == item);
    assert_eq!(read::<Element<I>>(&item), Some(41));

    assert_eq!(pkg.contacts.split(5, 9), 5);
    assert_eq!(pkg.contacts.grouped(Product { _0: 5, _1: 9 }), 9);
    let picks: [split::Output; 2] = [pkg.contacts.pick_split(), pkg.contacts.pick_grouped()];
    let _: &grouped::Output = &picks[0];
    assert_eq!(picks[0].specialize::<I>().call(Product { _0: 5, _1: 9 }), 5);
    assert_eq!(picks[1].specialize::<I>().call(Product { _0: 5, _1: 9 }), 9);
    let row: contacts::shapes::contacts::PairTail<Host> = Product {
        _0: Name::mk("partial".into()),
        _1: through::RowField2::<PairTail>::new(KeepPair),
    };
    let row = pkg
        .contacts
        .pair_tail(pkg.contacts.open_tail::<PairHead, Name<Host>>(row));
    let store = storage::<I>(73);
    assert!(
        row._1
            .specialize::<I>()
            .call(Pair::from_storage(store.clone()))
            .into_storage()
            == store
    );
    assert_eq!(read::<I>(&store), 73);
    let row: UnitDomain<Host> = Product {
        _0: Name::mk("label".into()),
        _1: unit::RowField2::<Host>::new(UnitAction),
    };
    type UnitRow = KioProduct<Name<Host>, unit::RowField2<Host>>;
    let boxed = storage::<UnitRow>(row);
    let carried = pkg.contacts.unit_domain_box(
        pkg.contacts
            .open_domain_box::<KioUnit>(Vault::from_storage(boxed.clone())),
    );
    assert!(carried.into_storage() == boxed);
    let row = pkg.contacts.open_domain::<KioUnit>(read::<UnitRow>(&boxed));
    assert_eq!(Name::get(pkg.contacts.apply_unit(row.clone())), "from Rust");
    assert_eq!(
        Name::get(pkg.contacts.apply_domain::<KioUnit>(row, ())),
        "from Rust"
    );

    let row = pkg.contacts.unit_domain(pkg.contacts.make_unit());
    assert_eq!(Name::get(row._1.specialize::<I>().call(())), "from Kio");
    assert_eq!(
        Name::get(pkg.contacts.apply_domain::<KioUnit>(row, ())),
        "from Kio"
    );
    println!("rank-N rows compose");
}
