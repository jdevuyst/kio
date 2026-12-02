use native_never::host::main::Host as MainHost;
use native_never::shapes::{KioBottom, KioType, Sum};

#[derive(Clone)]
struct Host;

impl MainHost for Host {
    fn stop(&self) -> ! {
        panic!("the host stop operation was not expected to run")
    }
}

fn facade_is_never(value: <KioBottom as KioType>::Facade) -> ! {
    value
}

fn main() {
    let _type_check: fn(<KioBottom as KioType>::Facade) -> ! = facade_is_never;
    let package = native_never::create(Host);
    match package.main.keep(Sum::Left(())) {
        Sum::Left(()) => (),
        Sum::Right(never) => match never {},
    }
}
