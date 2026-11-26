use contacts::ffi::exp::contacts::Packed::get as open;
use contacts::shapes::contacts::Text;
use contacts::shapes::nominal::contacts::Packed;
use contacts::shapes::{KioFn0, KioFn1, KioNative, KioType, KioUnit};
#[derive(Clone)]
struct Host;
impl contacts::host::contacts::Host for Host {
    type Text = String;
}
type Action = KioFn1<KioUnit, Text<Host>>;
struct Return(Action);
impl open::ContinuationImpl<open::Continuation<Action>> for Return {
    fn specialize<A: KioType>(&self) -> open::ContinuationFn<Action, A> {
        let action = self.0.clone();
        KioFn1::new(move |_| action.clone())
    }
}
fn main() {
    let pkg = contacts::create_contacts(Host);
    assert_eq!(pkg.contacts.run(), "native");
    let ordinary = pkg.contacts.offer();
    assert_eq!(ordinary.call(), "native");
    let cont = open::Continuation::<Action>::new(Return(ordinary.into()));
    let packed = Packed::<Host>::mk::<KioNative<i32>>(41);
    let transferred = pkg.contacts.reuse(cont.clone());
    assert_eq!(
        Packed::<Host>::get(packed.clone(), transferred).call(()),
        "native"
    );
    let ordinary: KioFn0<Text<Host>> = Packed::<Host>::get::<Action>(packed, cont).into();
    assert_eq!(pkg.contacts.invoke(ordinary), "native");
    println!("returned callback inferred");
}
