#[derive(Clone)]
struct LiveHost;

impl app::host::api::Host for LiveHost {
    type Str = String;

    fn open(&self) -> Self::Str {
        String::from("live")
    }
}

#[derive(Clone)]
struct OldHost;

#[allow(deprecated)]
impl app::host::api::Host for OldHost {
    type Str = String;

    fn open(&self) -> Self::Str {
        String::from("old host")
    }

    fn log(&self, _value: Self::Str) {
        panic!("removed log method dispatched")
    }

    fn archived(
        &self,
        _head: Self::Str,
        _value: app::ffi::env::api::archived::Value<Self>,
    ) -> app::ffi::env::api::archived::Output<Self> {
        panic!("removed archived method dispatched")
    }
}

#[allow(dead_code, deprecated, unreachable_code)]
fn retained_source_must_compile<H: app::host::AppHost>(host: &H) {
    app::host::api::Host::log(host, panic!("compile-time-only retained method witness"));
    let _ = app::host::api::Host::archived(
        host,
        panic!("compile-time-only retained method witness"),
        panic!("compile-time-only retained method witness"),
    );
}

fn main() {
    let pkg = app::create_app(LiveHost);
    let input = String::from("live");
    assert_eq!(pkg.api.echo(input.clone()), input);

    let old_pkg = app::create_app(OldHost);
    let old_input = String::from("old host");
    assert_eq!(old_pkg.api.echo(old_input.clone()), old_input);
}
