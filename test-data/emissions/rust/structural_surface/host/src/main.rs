use rust_structural_surface::ffi;
use rust_structural_surface::host::main::Host as RustStructuralSurfaceHost;
use rust_structural_surface::shapes::{KioFn1, KioNative, KioProduct, Product, Sum};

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
        (number, text, flag).into()
    }

    fn either3(&self) -> ffi::env::main::either3::Output<Self> {
        ffi::env::main::either3::Output::<Self>::Right(Sum::Right(true))
    }
}

fn main() {
    let package = rust_structural_surface::create(Host);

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
    let (_, text, _) = (&triple).into();
    assert_eq!(text, "eight");
    type Tail = KioProduct<KioNative<String>, KioNative<bool>>;
    let returned = package.main.keep_tail::<Tail>(triple);
    let (number, text, flag) = returned.into();
    assert_eq!((number, text.as_str(), flag), (8, "eight", true));
    let read = KioFn1::new(|value: Product<i32, Product<String, bool>>| {
        let (number, text, flag) = value.into();
        assert_eq!((text.as_str(), flag), ("eight", true));
        number
    });
    assert_eq!(package.main.inspect((number, text, flag).into(), read), 8);

    let grouped = package
        .main
        .keep_group(((9, "nine".to_owned()).into(), false).into());
    let (left, flag) = grouped.into();
    let (number, text) = left.into();
    assert_eq!((number, text.as_str(), flag), (9, "nine", false));

    let four = package
        .main
        .keep_four((2, "two".to_owned(), false, 11).into());
    let (first, _, tail) = (&four).into();
    assert_eq!((*first, tail._0, tail._1), (2, false, 11));
    let (number, text, flag, last) = four.into();
    assert_eq!((number, text.as_str(), flag, last), (2, "two", false, 11));

    match package.main.make_either3() {
        ffi::exp::main::make_either3::Output::<Host>::Left(_) => unreachable!(),
        ffi::exp::main::make_either3::Output::<Host>::Right(rest) => match rest {
            Sum::Left(_) => unreachable!(),
            Sum::Right(value) => assert!(value),
        },
    }
}
