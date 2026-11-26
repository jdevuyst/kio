#![deny(deprecated)]

#[derive(Clone)]
struct Host;

impl app::host::live::Host for Host {
    fn active(&self) {}
}

#[cfg(feature = "retired_module")]
use app::host::api as retired_module;

#[cfg(feature = "retired_trait")]
#[allow(deprecated)]
use app::host::api;

#[cfg(feature = "retired_trait")]
fn retired_trait<H: api::Host>() {}

fn main() {
    let package = app::create_app(Host);
    package.api.run();
    package.live.run();
    println!("live host excludes retired owner");
}
