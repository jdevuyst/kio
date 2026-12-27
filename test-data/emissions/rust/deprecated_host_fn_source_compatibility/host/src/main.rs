use app::shapes::Sum;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
struct LiveHost;

impl app::host::api::Host for LiveHost {
    type Str = String;

    fn open(&self) -> Self::Str {
        String::from("live")
    }
}

#[derive(Clone, Default)]
struct OldHost {
    retired_calls: Rc<RefCell<Vec<String>>>,
}

#[allow(deprecated)]
impl app::host::api::Host for OldHost {
    type Str = String;

    fn open(&self) -> Self::Str {
        String::from("old host")
    }

    fn always(&self) {
        self.retired_calls.borrow_mut().push(String::from("always"));
    }

    fn former(&self, never: !) {
        match never {}
    }

    fn recall<A: app::shapes::KioType>(&self, value: A::Facade) -> A::Facade {
        value
    }

    fn simultaneous(&self, _: (), never: !) {
        match never {}
    }

    fn log(&self, value: Self::Str) {
        self.retired_calls.borrow_mut().push(value);
    }

    fn archived(
        &self,
        head: Self::Str,
        value: app::ffi::env::api::archived::Value<Self>,
    ) -> app::ffi::env::api::archived::Output<Self> {
        self.retired_calls.borrow_mut().push(head);
        Sum::Left(value)
    }

    fn swap(
        &self,
        value: app::ffi::env::api::swap::Value<Self>,
    ) -> app::ffi::env::api::swap::Output<Self> {
        self.retired_calls.borrow_mut().push(String::from("swap"));
        let (first, second, tail) = value.into();
        (second, first, tail).into()
    }
}

#[allow(deprecated)]
fn call_retired_methods<H: app::host::Host>(
    host: &H,
    value: app::ffi::env::api::swap::Value<H>,
) -> (app::ffi::env::api::archived::Output<H>, H::Str) {
    let _: fn(&H, app::ffi::env::api::former::Never) = app::host::api::Host::former;
    let _: app::ffi::env::api::recall::Value<app::shapes::KioUnit> =
        app::host::api::Host::recall::<app::shapes::KioUnit>(host, ());
    app::host::api::Host::always(host);
    let (first, second, third, fourth) = app::host::api::Host::swap(host, value).into();
    app::host::api::Host::log(host, first);
    let result = app::host::api::Host::archived(host, second, Sum::Right(third));
    (result, fourth)
}

fn main() {
    let pkg = app::create(LiveHost);
    let input = String::from("live");
    assert_eq!(pkg.api.echo(input.clone()), input);

    let host = OldHost::default();
    let old_pkg = app::create(host.clone());
    let old_input = String::from("old host");
    assert_eq!(old_pkg.api.echo(old_input.clone()), old_input);
    assert!(host.retired_calls.borrow().is_empty());

    let [a, b, c, d] = ["a", "b", "c", "d"].map(String::from);
    let (result, last) = call_retired_methods(&host, (a, b, c, d).into());
    assert_eq!(*host.retired_calls.borrow(), ["always", "swap", "b", "a"]);
    assert!(matches!(result, Sum::Left(Sum::Right(value)) if value == "c"));
    assert_eq!(last, "d");
}
