use probe::shapes::{KioFn1, KioType};

#[derive(Clone)]
struct Host(char);

impl probe::host::api::Host for Host {
    fn decorate<A: KioType>(&self, callback: KioFn1<A, A>) -> KioFn1<A, A> {
        print!("{}", self.0);
        KioFn1::new(move |value| {
            print!("(");
            let result = callback.call(value);
            print!(")");
            result
        })
    }

    fn touch(&self) {
        print!("{}", self.0);
    }
}

fn main() {
    let a = probe::create(Host('A'));
    let saved = a.api.capture();
    let b = probe::create(Host('B'));
    b.api.deliver(saved.clone());
    a.api.deliver(b.api.capture());
    b.api.deliver(saved.clone());
    let chain = b.api.relay(saved.clone());
    let c = probe::create(Host('C'));
    c.api.deliver(chain.clone());
    a.api.deliver(chain.clone());
    b.api.deliver(c.api.relay(a.api.relay(chain)));
    b.api.resume(saved);
    println!();
}
