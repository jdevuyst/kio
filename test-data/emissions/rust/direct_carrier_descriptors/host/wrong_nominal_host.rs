use direct_carrier::host::api::Host as ApiHost;
use direct_carrier::shapes::nominal::api::Pair;
use direct_carrier::shapes::{KioNative, Product};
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
    let value = Pair::<First, KioNative<i32>>::mk(Product { _0: 1, _1: 2 });
    let _: Pair<Second, KioNative<i32>> = value;
}
