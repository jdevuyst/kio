use rust_structural_surface::ffi;
use rust_structural_surface::host::main::Host as RustStructuralSurfaceHost;
use rust_structural_surface::shapes::{Product, Sum};

#[derive(Clone)]
struct Host;

impl RustStructuralSurfaceHost for Host {
    type Bool = bool;
    type I32 = i32;
    type Str = String;

    fn pair(&self, number: Self::I32, text: Self::Str) -> ffi::env::main::pair::Output<Self> {
        Product {
            _0: number,
            _1: text,
        }
    }

    fn either(&self) -> ffi::env::main::either::Output<Self> {
        ffi::env::main::either::Output::<Self>::Left(42)
    }

    fn flat3(
        &self,
        number: Self::I32,
        text: Self::Str,
        flag: Self::Bool,
    ) -> ffi::env::main::flat3::Output<Self> {
        Product {
            _0: number,
            _1: Product { _0: text, _1: flag },
        }
    }

    fn either3(&self) -> ffi::env::main::either3::Output<Self> {
        ffi::env::main::either3::Output::<Self>::Right(Sum::Right(true))
    }
}

fn main() {
    let package = rust_structural_surface::create_rust_structural_surface(Host);

    let pair = package.main.make_pair(7, "seven".to_owned());
    assert_eq!(pair._0, 7);
    assert_eq!(pair._1, "seven");

    match package.main.make_either() {
        ffi::exp::main::make_either::Output::<Host>::Left(value) => {
            assert_eq!(value, 42)
        }
        ffi::exp::main::make_either::Output::<Host>::Right(_) => unreachable!(),
    }

    let triple = package.main.make_flat3(8, "eight".to_owned(), true);
    assert_eq!(
        (triple._0, triple._1._0, triple._1._1),
        (8, "eight".to_owned(), true)
    );

    match package.main.make_either3() {
        ffi::exp::main::make_either3::Output::<Host>::Left(_) => unreachable!(),
        ffi::exp::main::make_either3::Output::<Host>::Right(rest) => match rest {
            Sum::Left(_) => unreachable!(),
            Sum::Right(value) => assert!(value),
        },
    }
}
