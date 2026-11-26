#[derive(Clone)]
struct Host;

fn main() {
    let package = identity::create_identity(Host);
    assert_eq!(package.api.relay(42_i32), 42);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let seen = calls.clone();
    let callback = package.api.relay(move |value: i32| {
        seen.set(seen.get() + 1);
        value + 1
    });
    assert_eq!(calls.get(), 0);
    assert_eq!(callback(41), 42);
    assert_eq!(calls.get(), 1);
    println!("native generic identity preserved");
}
