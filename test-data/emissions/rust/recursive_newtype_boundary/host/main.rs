#![forbid(unsafe_code)]

use rust_recursive_newtype_boundary::host::recursive_boundary::Host as RustRecursiveNewtypeBoundaryHost;
use rust_recursive_newtype_boundary::shapes::{KioValue, Product, Sum};

#[derive(Clone)]
struct Host;

impl RustRecursiveNewtypeBoundaryHost for Host {
    type I32 = i32;
}

type Tree = rust_recursive_newtype_boundary::shapes::nominal::recursive_boundary::Tree<Host>;
type Forest = rust_recursive_newtype_boundary::shapes::nominal::recursive_boundary::Forest<Host>;

fn tree_facade(value: Tree) -> Tree {
    KioValue::<Tree>::pack(value).unpack()
}

fn forest_facade(value: Forest) -> Forest {
    KioValue::<Forest>::pack(value).unpack()
}

fn inspect_forest(value: Forest, expected: i32) {
    let payload: Sum<(), Product<Tree, Forest>> = Forest::get(value);
    let Sum::Right(Product {
        _0: child,
        _1: tail,
    }) = payload
    else {
        panic!("expected a nonempty forest");
    };
    let child_payload: Sum<i32, Forest> = Tree::get(child);
    assert!(matches!(child_payload, Sum::Left(value) if value == expected));
    let tail_payload: Sum<(), Product<Tree, Forest>> = Forest::get(tail);
    assert!(matches!(tail_payload, Sum::Left(())));
}

fn main() {
    let package = rust_recursive_newtype_boundary::create_rust_recursive_newtype_boundary(Host);
    let leaf: Tree = tree_facade(package.recursive_boundary.leaf(41));
    let empty: Forest = forest_facade(package.recursive_boundary.empty());
    assert!(matches!(Forest::get(empty.clone()), Sum::Left(())));
    let forest: Forest = package.recursive_boundary.graft(leaf, empty);
    let node: Tree = package.recursive_boundary.node(forest);
    let payload: Sum<i32, Forest> = Tree::get(node);
    let Sum::Right(forest) = payload else {
        panic!("expected a forest node");
    };
    inspect_forest(forest_facade(forest), 41);

    let child: Tree = tree_facade(Tree::mk(Sum::Left(7)));
    let tail: Forest = forest_facade(Forest::mk(Sum::Left(())));
    let constructed: Forest = Forest::mk(Sum::Right(Product {
        _0: child,
        _1: tail,
    }));
    inspect_forest(constructed, 7);
}
