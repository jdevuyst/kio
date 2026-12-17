#[derive(Clone)]
struct Host(char);

impl probe::host::api::Host for Host {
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
    let chain = b.api.relay(saved);
    let c = probe::create(Host('C'));
    c.api.deliver(chain.clone());
    a.api.deliver(chain.clone());
    b.api.deliver(c.api.relay(a.api.relay(chain)));
    println!();
}
