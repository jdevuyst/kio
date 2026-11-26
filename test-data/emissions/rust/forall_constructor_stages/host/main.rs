#![forbid(unsafe_code)]

use rust_forall_constructor_stages::ffi::exp::api::{
    function_control as function, ignore, relay, relay_unit as unit, twice,
};
use rust_forall_constructor_stages::host::api::Host as RustForallConstructorStagesHost;
use rust_forall_constructor_stages::shapes::{KioFn1, KioNative, KioType, KioUnit};
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

#[derive(Clone)]
struct Host;

impl RustForallConstructorStagesHost for Host {
    type I32 = i32;
}

struct Counter(Rc<Cell<i32>>);

impl Counter {
    fn tick(&self) -> i32 {
        let next = self.0.get() + 1;
        self.0.set(next);
        next
    }
}

impl ignore::ValueImpl<ignore::Value> for Counter {
    fn specialize<A: KioType>(&self) {
        self.tick();
    }
}

impl relay::ValueField1Impl<relay::ValueField1<Host>> for Counter {
    fn specialize<A: KioType>(&self) -> relay::ValueField1Stage2<Host> {
        relay::ValueField1Stage2::new(SecondStage(Counter(self.0.clone())))
    }
}

struct SecondStage(Counter);

impl relay::ValueField1Stage2Impl<relay::ValueField1Stage2<Host>> for SecondStage {
    fn specialize<B: KioType>(&self) -> i32 {
        self.0.tick()
    }
}

impl function::ValueImpl<function::Value> for Counter {
    fn specialize<A: KioType>(&self) -> KioFn1<A, A> {
        let count = Counter(self.0.clone());
        KioFn1::new(move |value| {
            count.tick();
            value
        })
    }
}

impl unit::ValueImpl<unit::Value<Host>> for Counter {
    fn specialize<A: KioType>(&self) -> unit::ValueFn<Host> {
        let count = Self(self.0.clone());
        KioFn1::new(move |()| count.tick())
    }
}

struct PanickingStage(Counter);

impl ignore::ValueImpl<ignore::Value> for PanickingStage {
    fn specialize<A: KioType>(&self) {
        self.0.tick();
        std::panic::panic_any("stage failure");
    }
}

fn main() {
    let package = rust_forall_constructor_stages::create_rust_forall_constructor_stages(Host);
    assert_eq!(package.api.run(), 52);

    let count = Rc::new(Cell::new(0));
    let unit_callback = package
        .api
        .relay_unit(unit::Value::new(Counter(count.clone())));
    let unit_callback = unit_callback.specialize::<KioNative<String>>();
    assert_eq!(count.get(), 0);
    assert_eq!(unit_callback.call(()), 1);
    assert_eq!(unit_callback.call(()), 2);

    let count = Rc::new(Cell::new(0));
    let value = ignore::Value::new(Counter(count.clone()));
    assert_eq!(count.get(), 0, "constructing a forall ran its body");
    package.api.ignore(value.clone());
    assert_eq!(
        count.get(),
        0,
        "transporting an ignored forall ran its body"
    );
    value.specialize::<KioUnit>();
    assert_eq!(count.get(), 1);
    value.specialize::<KioNative<String>>();
    assert_eq!(
        count.get(),
        2,
        "a second application reused a cached result"
    );
    println!("unit stages: {}", count.get());

    let count = Rc::new(Cell::new(0));
    let value = twice::Value::new(Counter(count.clone()));
    assert_eq!(count.get(), 0);
    package.api.twice(value);
    assert_eq!(
        count.get(),
        2,
        "Kio applications did not each run the stage"
    );
    println!("kio applications: {}", count.get());

    let count = Rc::new(Cell::new(0));
    let value = relay::Value::<Host> {
        _0: relay::ValueField1::<Host>::new(Counter(count.clone())),
        _1: (),
    };
    assert_eq!(count.get(), 0, "constructing a nested forall ran its body");
    let returned = package.api.relay(value);
    assert_eq!(count.get(), 0, "relaying a nested forall ran its body");
    let first = returned
        ._0
        .specialize::<KioUnit>()
        .specialize::<KioNative<String>>();
    let second = returned
        ._0
        .specialize::<KioNative<String>>()
        .specialize::<KioUnit>();
    assert_eq!((first, second, count.get()), (1, 2, 2));
    println!("nested result stages: {first} {second}");

    let count = Rc::new(Cell::new(0));
    let value = function::Value::new(Counter(count.clone()));
    assert_eq!(count.get(), 0);
    let returned = package.api.function_control(value);
    assert_eq!(count.get(), 0);
    assert_eq!(returned.specialize::<KioNative<i32>>().call(17), 17);
    assert_eq!(
        returned
            .specialize::<KioNative<String>>()
            .call("kept".to_owned()),
        "kept"
    );
    assert_eq!(count.get(), 2);
    println!("function stages: {}", count.get());

    let count = Rc::new(Cell::new(0));
    let value = ignore::Value::new(PanickingStage(Counter(count.clone())));
    assert_eq!(count.get(), 0, "constructing a throwing stage ran it");
    package.api.ignore(value.clone());
    assert_eq!(count.get(), 0);
    for expected in 1..=2 {
        let error = catch_unwind(AssertUnwindSafe(|| value.specialize::<KioUnit>()))
            .expect_err("stage did not throw");
        assert_eq!(error.downcast_ref::<&str>(), Some(&"stage failure"));
        assert_eq!(count.get(), expected);
    }
    println!("panicking stages: {}", count.get());
}
