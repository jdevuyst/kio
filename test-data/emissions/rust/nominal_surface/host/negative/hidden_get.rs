use rust_nominal_surface::host::main::Host as HostContract;
use rust_nominal_surface::shapes::nominal::main::WriteOnly;
#[derive(Clone)] struct Host;
impl HostContract for Host { type I32 = i32; type Str = String; type Scalar = i32; }
fn main() { let w = WriteOnly::<Host>::mk(1); let _ = WriteOnly::<Host>::get(w); }
