use rust_nominal_surface::host::main::Host as RustNominalSurfaceHost;
use rust_nominal_surface::shapes::{KioNative, KioStoredValue, KioType};
use rust_nominal_surface::shapes::nominal::left::Token as LeftToken;
use rust_nominal_surface::shapes::nominal::main::{Boxed, Name, Pair, Value, Wrap};
use rust_nominal_surface::shapes::nominal::right::Token as RightToken;

#[derive(Clone, Debug, PartialEq)]
struct Scalar(i32);

#[derive(Clone)]
struct Host;

impl RustNominalSurfaceHost for Host {
    type I32 = i32;
    type Scalar = Scalar;
    type Str = String;
}

fn exact_nominal_paths(
    _: Wrap<Host>,
    _: Boxed<Host>,
    _: Pair<Host>,
    _: Name<Host>,
    _: Value<Host>,
    _: LeftToken<Host>,
    _: RightToken<Host>,
) {
}

fn main() {
    let package = rust_nominal_surface::create_rust_nominal_surface(Host);

    let left: &rust_nominal_surface::exports::left::ExtraLeaf<Host> = &package.left.extra_leaf;
    let right: &rust_nominal_surface::exports::right::ExtraLeaf<Host> = &package.right.extra_leaf;
    let leading: &rust_nominal_surface::exports::left::_ExtraLeaf<Host> = &package.left._extra_leaf;
    let trailing: &rust_nominal_surface::exports::left::ExtraLeaf_<Host> = &package.left.extra_leaf_;
    left.answer();
    right.answer();
    leading.answer();
    trailing.answer();
    type SameOwnerNominal = rust_nominal_surface::shapes::nominal::left::extra_leaf::ExtraLeaf<Host>;
    SameOwnerNominal::get(SameOwnerNominal::mk(()));
    let stored: KioStoredValue = KioNative::<i32>::into_stored(17);
    assert_eq!(stored.clone().assume_type::<KioNative<i32>>().unpack(), 17);

    // Public members remain usable while both values travel through structural shells.
    let w = rust_nominal_surface::shapes::nominal::main::WriteOnly::<Host>::mk(31);
    let r = package.main.make_read_only(47);
    let pair = package.main.keep_mixed(rust_nominal_surface::shapes::Product { _0: w, _1: r });
    assert_eq!(package.main.read_write_only(pair._0), 31);
    assert_eq!(rust_nominal_surface::shapes::nominal::main::ReadOnly::<Host>::get(pair._1), 47);
    let choice = package.main.keep_choice(rust_nominal_surface::shapes::Sum::Right(package.main.make_read_only(19)));
    match choice {
        rust_nominal_surface::shapes::Sum::Right(v) => assert_eq!(rust_nominal_surface::shapes::nominal::main::ReadOnly::<Host>::get(v), 19),
        rust_nominal_surface::shapes::Sum::Left(_) => panic!("wrong arm"),
    }
    let left_choice = package.main.keep_choice(rust_nominal_surface::shapes::Sum::Left(
        rust_nominal_surface::shapes::nominal::main::WriteOnly::<Host>::mk(29),
    ));
    match left_choice {
        rust_nominal_surface::shapes::Sum::Left(v) => assert_eq!(package.main.read_write_only(v), 29),
        rust_nominal_surface::shapes::Sum::Right(_) => panic!("wrong arm"),
    }
    let wrapped = package.main.wrap(42);
    assert_eq!(package.main.unwrap(wrapped), 42);

    let boxed = package.main.box_scalar(Scalar(7));
    assert_eq!(package.main.unbox_scalar(boxed), Scalar(7));

    let name = package.main.make_name("Kio".to_owned());
    assert_eq!(package.main.read_name(name), "Kio");
    let value = package.main.make_value(9);
    assert_eq!(package.main.read_value(value), 9);

    let left: LeftToken<Host> = package.left.token();
    let right: RightToken<Host> = package.right.token();

    let wrap = Wrap::<Host>::mk(1);
    let boxed = Boxed::<Host>::mk(Scalar(2));
    let pair = package
        .main
        .pair_boxed(boxed, Boxed::<Host>::mk(Scalar(3)));
    let name = Name::<Host>::mk("name".to_owned());
    let value = Value::<Host>::mk(4);
    exact_nominal_paths(
        wrap,
        Boxed::<Host>::mk(Scalar(5)),
        pair,
        name,
        value,
        left,
        right,
    );
}
