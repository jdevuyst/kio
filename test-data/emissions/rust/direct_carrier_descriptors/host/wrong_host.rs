use direct_carrier::host::api::Host as ApiHost;
use direct_carrier::shapes::KioNative;
use direct_carrier::shapes::api::Box as HostBox;
#[derive(Clone)]
struct First;
#[derive(Clone)]
struct Second;
impl ApiHost for First {
    type Box = i32;
}
impl ApiHost for Second {
    type Box = i32;
}
fn main() {
    let value = HostBox::<First, KioNative<i32>>::from_storage(42);
    let _: HostBox<Second, KioNative<i32>> = value;
}
