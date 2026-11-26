use contacts::shapes::contacts::Box as Boxed;
#[allow(deprecated)]
use contacts::shapes::contacts::TokenConstructor;
use contacts::shapes::contacts::{
    Both, Cell, CellConstructor, CellConstructor_, Named, TokenConstructor_,
};
use contacts::shapes::nominal::contacts::{Higher, Name};
use contacts::shapes::{KioNative, KioType, KioTypeConstructor1, KioUnit, Product};
use std::rc::Rc;
#[derive(Clone)]
struct Host;
#[derive(Clone)]
struct Storage(Rc<i32>);
impl PartialEq for Storage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl contacts::host::contacts::Host for Host {
    type Text = String;
    type Box = Storage;
    type Cell = Storage;

    #[allow(deprecated)]
    fn old(&self, _: Higher<Self, TokenConstructor<Self>>) {
        panic!("the package cannot invoke a retired method")
    }
}
#[derive(Clone)]
struct Constant;
impl KioTypeConstructor1 for Constant {
    type Apply<A: KioType> = KioNative<i32>;
}
type C = CellConstructor<Host>;
fn main() {
    let pkg = contacts::create_contacts(Host);
    let token = Storage(Rc::new(15));
    let cell = Cell::<Host, KioUnit>::from_storage(token.clone());
    let row: Named<Host> = Product {
        _0: Name::mk("label".into()),
        _1: Boxed::from_storage(token.clone()),
    };
    let row: CellConstructor_<Host> = pkg.contacts.colliding(row);
    let row: TokenConstructor_<Host> = pkg.contacts.keep(row);
    let passed: Both<Host, C> = pkg.contacts.named(row);
    assert!(pkg.contacts.pass::<C>(passed)._1.into_storage() == token);
    let token2 = pkg.contacts.touch::<C>(cell).into_storage();
    assert!(token == token2);
    assert_eq!(pkg.contacts.touch::<Constant>(41), 41);
    println!("native and declared applications agree");
}
