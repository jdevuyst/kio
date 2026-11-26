use contacts::shapes::{KioFn2, KioFunction2, KioNative, KioUnit, Product};
#[derive(Clone)]
struct Host;

fn main() {
    type I = KioNative<i32>;
    type Split = KioFunction2<I, I, I>;
    let pkg = contacts::create_contacts(Host);
    assert_eq!(pkg.contacts.split(2, 3), 3);
    let split = KioFn2::new(|left, right| left + right);
    let get = pkg.contacts.capture::<Split>(split.into());
    let unary = get.specialize::<KioUnit>();
    let a = unary.call(Product { _0: 15, _1: 26 });
    let split: KioFn2<I, I, I> = pkg.contacts.select::<Split>(get).into();
    let b = split.call(9, 15);
    assert_eq!((a, b), (41, 24));
    println!("{a} {b}");
}
