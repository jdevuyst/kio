//! Run the optimizer's own match and projection functions on small trees.
//! The leaves supply the observations made by the size, free-variable
//! and purity analyses. These checks concern the consumers of those facts.

use std::io::{self, BufRead};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Enriched;

mod ast {
    #[derive(Clone, Debug, PartialEq)]
    pub struct EnrichedArm<T> {
        pub param: String,
        pub body: super::Expr<T>,
        pub meta: usize,
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Expr<T> {
    Leaf(usize, usize, bool),
    EnrichedMatch {
        occurrence: usize,
        scrutinee: Box<Self>,
        arms: Vec<ast::EnrichedArm<T>>,
        scrutinee_ty: usize,
        result_ty: usize,
        meta: usize,
        ext: T,
    },
    Seq {
        occurrence: usize,
        value: Box<Self>,
        body: Box<Self>,
        meta: usize,
    },
}

type Tree = Expr<Enriched>;
type Arm = ast::EnrichedArm<Enriched>;

impl Tree {
    fn meta(&self) -> &usize {
        match self {
            Self::Leaf(i, ..) => i,
            Self::EnrichedMatch { meta, .. } | Self::Seq { meta, .. } => meta,
        }
    }
}

fn is_pure(e: &Tree) -> bool {
    matches!(e, Tree::Leaf(_, _, true))
}

fn ir_node_count(e: &Tree) -> usize {
    let Tree::Leaf(_, n, _) = e else {
        panic!("expected arm body")
    };
    *n
}

fn free_vars(e: &Tree) -> [String; 1] {
    [e.meta().to_string()]
}

include!("rules.rs");

fn branch(param: usize, body: Tree) -> Arm {
    Arm {
        param: param.to_string(),
        body,
        meta: param + 10,
    }
}

fn dispatch(on: Tree, arms: Vec<Arm>, input: usize, output: usize) -> Tree {
    Tree::EnrichedMatch {
        occurrence: 0,
        scrutinee: Box::new(on),
        arms,
        scrutinee_ty: input,
        result_ty: output,
        meta: output + 100,
        ext: Enriched,
    }
}

fn fusion(p: usize, q: usize, size: usize, expected: bool) {
    let src = Tree::Leaf(8, 1, false);
    let inside = |i| Tree::Leaf(i + 4, 1, false);
    let inner = dispatch(
        src.clone(),
        vec![branch(0, inside(0)), branch(1, inside(1))],
        42,
        43,
    );
    let arms = vec![
        branch(3, Tree::Leaf(p, 1, false)),
        branch(4, Tree::Leaf(q, size - 1, false)),
    ];
    let original = dispatch(inner, arms.clone(), 43, 44);
    let mut changed = false;
    let out = match_fusion(original.clone(), &mut changed);
    assert_eq!(changed, expected, "fusion {p} {q} {size}");
    let wanted = if expected {
        let nested = |i| branch(i, dispatch(inside(i), arms.clone(), 43, 44));
        dispatch(src, vec![nested(0), nested(1)], 42, 44)
    } else {
        original
    };
    assert_eq!(out, wanted);
}

fn execute(e: &Tree, events: &mut Vec<usize>) -> usize {
    match e {
        Tree::Leaf(id, _, pure) => {
            if !pure {
                events.push(*id);
            }
            *id
        }
        Tree::Seq { value, body, .. } => {
            execute(value, events);
            execute(body, events)
        }
        _ => panic!("unexpected projection result"),
    }
}

fn pick(n: usize, mask: usize, index: usize, expected: bool, trace: &str) {
    let items: Vec<_> = (0..n)
        .map(|i| Tree::Leaf(i, 1, mask & (1 << i) != 0))
        .collect();
    let ok = can_pick_with_leading_effects(&items, index);
    assert_eq!(ok, expected, "pick {n} {mask} {index}");
    let mut events = Vec::new();
    let selected = if ok {
        execute(&pick_with_leading_effects(items, index), &mut events)
    } else {
        items
            .iter()
            .map(|x| execute(x, &mut events))
            .collect::<Vec<_>>()[index]
    };
    assert_eq!(selected, index);
    assert_eq!(format!("{events:?}").replace(' ', ""), trace);
}

fn main() {
    let mut seen = (0, 0);
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut parts = line.split_whitespace();
        let kind = parts.next().unwrap();
        let mut next = || parts.next().unwrap().parse::<usize>().unwrap();
        let (a, b, c) = (next(), next(), next());
        let expected = parts.next().unwrap().parse().unwrap();
        match kind {
            "fusion" => {
                fusion(a, b, c, expected);
                seen.0 += 1;
            }
            "pick" => {
                pick(a, b, c, expected, parts.next().unwrap());
                seen.1 += 1;
            }
            _ => panic!("unrecognized optimizer operation"),
        }
        assert!(parts.next().is_none());
    }
    assert_eq!(seen, (80, 640));
}
