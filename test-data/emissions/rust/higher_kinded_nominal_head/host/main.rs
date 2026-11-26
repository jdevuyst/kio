use head::shapes::api::BoxConstructor;
use head::shapes::nominal::api::Higher;

#[derive(Clone)]
struct Host;

impl head::host::api::Host for Host {
    type Number = i32;

    fn round(&self, value: Higher<Self, BoxConstructor<Self>>) -> Higher<Self, BoxConstructor<Self>> {
        Higher::mk(Higher::get(value) + 1)
    }
}

fn main() {
    assert_eq!(head::create_head(Host).api.exercise(), 98);
    println!("saturated higher-kinded nominal uses its exact descriptor");
}
