use rust_nominal_surface::host::main::Host as HostContract;
use rust_nominal_surface::shapes::nominal::main::ReadOnly;
#[derive(Clone)] struct Host;
impl HostContract for Host { type I32 = i32; type Str = String; type Scalar = i32; }
fn main() { let _ = ReadOnly::<Host>::mk(1); }
