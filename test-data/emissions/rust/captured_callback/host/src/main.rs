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
    b.api.deliver(saved);
    println!();
}
