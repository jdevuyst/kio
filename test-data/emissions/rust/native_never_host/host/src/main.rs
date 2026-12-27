use native_never::host::main::Host as MainHost;
use native_never::shapes::{KioBottom, KioFn0, KioFn1, KioType, KioUnit, Product, Sum};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone)]
struct Host(Arc<AtomicUsize>);

impl MainHost for Host {
    type Token = Arc<u32>;

    fn stop(&self) -> ! {
        resume_unwind(Box::new(self.0.fetch_add(1, Ordering::SeqCst)))
    }

    fn before(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }

    fn discard(&self, _: (), never: !) {
        match never {}
    }

    fn cancel(&self, never: !) {
        match never {}
    }

    fn grouped(&self, value: Product<(), !>) {
        match value._1 {}
    }

    fn former(&self, never: !) {
        match never {}
    }

    fn recall<A: KioType>(&self, value: A::Facade) -> A::Facade {
        value
    }

    fn save<A: KioType, B: KioType>(&self, _: Self::Token, _: A::Facade, _: B::Facade, never: !) {
        match never {}
    }

    fn relay(&self, never: !, _: KioFn0<KioUnit>) -> KioFn0<KioUnit> {
        match never {}
    }

    fn pass<A: KioType>(
        &self,
        value: Sum<(), !>,
        token: A::Facade,
        callback: KioFn0<KioUnit>,
    ) -> Product<Sum<(), !>, Product<A::Facade, KioFn1<KioUnit, KioUnit>>> {
        assert_eq!(self.0.fetch_add(1, Ordering::SeqCst), 0);
        callback.call();
        (value, token, callback.into()).into()
    }

    fn stop_sum(&self) -> Sum<!, !> {
        self.stop()
    }
}

#[cfg(feature = "swapped")]
fn transposed<A: KioType, B: KioType>() {
    let _: fn(&Host, Arc<u32>, B::Facade, A::Facade, !) = Host::save::<A, B>;
}

fn keeps_host<T>(save: impl FnOnce(&native_never::Package<Host>) -> T) {
    let host = Host(Arc::new(AtomicUsize::new(0)));
    let alive = Arc::downgrade(&host.0);
    let package = native_never::create(host);
    let method = save(&package);
    drop(package);
    assert!(alive.upgrade().is_some());
    drop(method);
    assert!(alive.upgrade().is_none());
}

fn saved_methods_keep_their_environment() {
    keeps_host(|p| p.main.cancel_later());
    keeps_host(|p| p.main.grouped_later());
    keeps_host(|p| p.main.former_later());
    keeps_host(|p| p.main.relay_later());
    let host = Host(Arc::new(AtomicUsize::new(0)));
    let alive = Arc::downgrade(&host.0);
    let package = native_never::create(host);
    let token = Arc::new(17);
    let saved = Arc::downgrade(&token);
    let method = package.main.save_later(token);
    drop(package);
    assert!(saved.upgrade().is_some());
    assert!(alive.upgrade().is_some());
    drop(method);
    assert!(saved.upgrade().is_none());
    assert!(alive.upgrade().is_none());
}

fn stopped_at(expected: usize, invoke: impl FnOnce()) {
    let payload = catch_unwind(AssertUnwindSafe(invoke)).expect_err("host stop must propagate");
    assert_eq!(payload.downcast_ref::<usize>(), Some(&expected));
}

fn live_alternative_forwards_and_retains_its_callback() {
    let calls = Arc::new(AtomicUsize::new(0));
    let package = native_never::create(Host(calls.clone()));
    let token = Arc::new(13);
    let (value, returned, callback) = package.main.pass_token(Sum::Left(()), token.clone()).into();
    assert!(matches!(value, Sum::Left(())));
    assert!(Arc::ptr_eq(&token, &returned));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    drop(package);
    callback.call(());
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    drop(callback);
    assert_eq!(Arc::strong_count(&calls), 1);
}

fn facade_is_never(value: <KioBottom as KioType>::Facade) -> ! {
    value
}

fn main() {
    saved_methods_keep_their_environment();
    live_alternative_forwards_and_retains_its_callback();
    let _type_check: fn(<KioBottom as KioType>::Facade) -> ! = facade_is_never;
    let calls = Arc::new(AtomicUsize::new(0));
    let package = native_never::create(Host(calls.clone()));
    let _: fn(&Host, native_never::ffi::env::main::former::Never) = Host::former;
    let token = Arc::new(42);
    assert!(Arc::ptr_eq(&package.main.recalled(token.clone()), &token));
    match package.main.keep(Sum::Left(())) {
        Sum::Left(()) => (),
        Sum::Right(never) => match never {},
    }
    let stopped = package.main.stop_later();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    stopped_at(0, || package.main.stop_now());
    stopped_at(1, || package.main.stop_void());
    // The first argument runs before the second argument stops execution.
    stopped_at(3, || package.main.discard_stop());
    stopped_at(4, || {
        let _ = package.main.stop_in_pair();
    });
    let discard = package.main.discard_later();
    stopped_at(6, || package.main.discard_using(discard));
    stopped_at(7, || {
        let _ = package.main.stopped_sum();
    });
    drop(package);
    stopped_at(8, || stopped.call());
    drop(stopped);
    assert_eq!(Arc::strong_count(&calls), 1);
}
