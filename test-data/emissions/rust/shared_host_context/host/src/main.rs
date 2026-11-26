use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

struct Host {
    id: i32,
    clones: Arc<AtomicUsize>,
}
impl Clone for Host {
    fn clone(&self) -> Self {
        self.clones.fetch_add(1, Ordering::SeqCst);
        Self {
            id: self.id + 100,
            clones: self.clones.clone(),
        }
    }
}
impl context::host::api::Host for Host {
    type I32 = i32;
    fn read(&self, value: i32) -> i32 {
        self.id + value
    }
}
#[cfg(feature = "threadsafe")]
fn assert_send_sync<T: Send + Sync>(_: &T) {}

fn main() {
    let clones = Arc::new(AtomicUsize::new(0));
    let first = context::create_context(Host {
        id: 11,
        clones: clones.clone(),
    });
    let second = context::create_context(Host {
        id: 22,
        clones: clones.clone(),
    });
    assert_eq!(first.api.direct(), 11);
    assert_eq!(second.api.direct(), 22);
    let cloned_package = first.clone();
    assert_eq!(cloned_package.api.direct(), 11);
    drop(cloned_package);
    let callback = first.api.callback();
    let second_callback = second.api.callback();
    #[cfg(feature = "threadsafe")]
    {
        assert_send_sync(&first);
        assert_send_sync(&callback);
    }
    let host_callback = first.api.host_callback();
    drop(first);
    assert_eq!(second.api.direct(), 22);
    assert_eq!(callback.call(0), 11);
    assert_eq!(second_callback.call(0), 22);
    assert_eq!(host_callback.call(1), 12);
    assert_eq!(clones.load(Ordering::SeqCst), 0);
    println!("host context preserved");
}
