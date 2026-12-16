use std::cell::RefCell;
#[cfg(feature = "threadsafe")]
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
#[cfg(not(feature = "threadsafe"))]
use std::{cell::Cell, rc::Rc};

#[cfg(feature = "threadsafe")]
type Count = Arc<AtomicUsize>;
#[cfg(not(feature = "threadsafe"))]
type Count = Rc<Cell<usize>>;

fn count(value: &Count) -> usize {
    #[cfg(feature = "threadsafe")]
    return value.load(Ordering::SeqCst);
    #[cfg(not(feature = "threadsafe"))]
    return value.get();
}

thread_local! {
    static REENTER: RefCell<Option<Box<dyn FnOnce() -> i32>>> = const { RefCell::new(None) };
    static TRACE: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
}

struct Host {
    id: i32,
    calls: Count,
}

impl Clone for Host {
    fn clone(&self) -> Self {
        panic!("cloning a package must retain the original host");
    }
}

impl context::host::api::Host for Host {
    type I32 = i32;
    fn read(&self, value: i32) -> i32 {
        #[cfg(feature = "threadsafe")]
        self.calls.fetch_add(1, Ordering::SeqCst);
        #[cfg(not(feature = "threadsafe"))]
        self.calls.set(self.calls.get() + 1);

        TRACE.with(|t| t.borrow_mut().push(self.id));
        let nested = REENTER.with(|slot| slot.borrow_mut().take());
        let extra = nested.map_or(0, |invoke| invoke());
        TRACE.with(|t| t.borrow_mut().push(-self.id));
        self.id + value + extra
    }
}

fn main() {
    let a = Count::default();
    let b = Count::default();
    let first = context::create(Host {
        id: 11,
        calls: a.clone(),
    });
    let second = context::create(Host {
        id: 22,
        calls: b.clone(),
    });
    // Generated trait and storage paths must survive user names in both modes.
    {
        use context::shapes::nominal::api::{Arc, Clone, Rc};
        use context::shapes::KioNative;
        type Number = KioNative<i32>;
        let result = first.api.relay(Rc::<Host>::mk(17));
        assert_eq!(Arc::<Host>::get(result), 17);
        let value = Clone::<Host>::mk(23);
        assert_eq!(Clone::<Host>::get(first.api.echo(value.clone())), 23);
        assert_eq!(Clone::<Host>::get(value), 23);
        assert_eq!(
            first
                .api
                .keep::<Number, Number, Number, _, _, _>(31, 37, 41),
            31
        );
    }
    let handle = first.clone();
    let callback = first.api.callback();
    let read = first.api.host_callback();
    let other = second.api.callback();
    drop(first);
    drop(second);

    // Re-enter the first host via the second. The thread-local trace
    // checks synchronous nesting on the calling thread.
    let exercise = move || {
        REENTER.with(|slot| {
            slot.replace(Some(Box::new(move || {
                REENTER.with(|slot| slot.replace(Some(Box::new(move || read.call(3)))));
                other.call(2)
            })));
        });
        assert_eq!(handle.api.direct(), 11 + 22 + 2 + 11 + 3);
        assert_eq!(TRACE.with(|t| t.take()), [11, 22, 11, -11, -22, -11]);
        drop(handle);
        assert_eq!(callback.call(4), 15);
        assert_eq!(TRACE.with(|t| t.take()), [11, -11]);
    };
    #[cfg(not(feature = "threadsafe"))]
    exercise();
    #[cfg(feature = "threadsafe")]
    std::thread::spawn(exercise).join().unwrap();
    assert_eq!((count(&a), count(&b)), (3, 1));

    #[cfg(feature = "threadsafe")]
    {
        // Both a handle and a callback can also be shared by reference.
        let shared = context::create(Host {
            id: 33,
            calls: a.clone(),
        });
        let callback = shared.api.callback();
        std::thread::scope(|scope| {
            let task = scope.spawn(|| (shared.api.direct(), callback.call(8)));
            assert_eq!(shared.api.direct(), 33);
            assert_eq!(callback.call(9), 42);
            assert_eq!(task.join().unwrap(), (33, 41));
        });
        assert_eq!(count(&a), 7);
    }
    println!("host context preserved");
}
