use std::collections::BTreeSet;
use std::io;

type TypeGoalRef = u32;
type Error = ();
#[derive(Clone)]
struct Lowered;
#[derive(Clone)]
struct Name {
    name: String,
}

#[derive(Clone)]
enum Type<P> {
    Goal {
        goal: TypeGoalRef,
        args: Vec<Self>,
    },
    Function {
        param: Box<Self>,
        ret: Box<Self>,
    },
    Product {
        left: Box<Self>,
        right: Box<Self>,
    },
    Sum {
        left: Box<Self>,
        right: Box<Self>,
    },
    Path {
        segments: Vec<Name>,
        args: Vec<Self>,
    },
    Forall {
        param: Name,
        body: Box<Self>,
    },
    Unit {},
    Bottom {},
    Infer {
        phase: std::marker::PhantomData<P>,
    },
}
impl Type<Lowered> {
    fn as_type(&self) -> &Self {
        self
    }
}

#[derive(Clone)]
struct ScopedType {
    ty: Type<Lowered>,
}
struct GoalDelta;
struct Store(Vec<Option<ScopedType>>);

impl Store {
    fn binding(&self, goal: TypeGoalRef, _: Option<&GoalDelta>) -> Option<ScopedType> {
        self.0[goal as usize].clone()
    }
}

mod solver {
    use super::*;
    include!("solver.rs");

    pub(super) fn found(store: &Store, candidate: &ScopedType, needle: u32) -> bool {
        let mut seen = BTreeSet::new();
        let result = store
            .occurs(needle, candidate, &GoalDelta, &mut seen)
            .unwrap();
        if !result {
            assert!(seen.is_empty());
        }
        result
    }
}

// The oracle sees only outgoing edges. Vary the syntax enclosing each edge
// and include a second path to a goal without changing reachability.
fn candidate(mask: u32, seed: u32) -> ScopedType {
    use Type::*;
    let mut ty = Unit {};
    let name = || Name { name: "T".into() };
    for i in 0..5 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let goal = Goal {
            goal: i,
            args: vec![],
        };
        let (left, right) = if (seed + i) % 2 == 0 {
            (Box::new(ty), Box::new(goal))
        } else {
            (Box::new(goal), Box::new(ty))
        };
        ty = match (seed / 2 + i) % 6 {
            0 => Function {
                param: left,
                ret: right,
            },
            1 => Product { left, right },
            2 => Sum { left, right },
            3 => Path {
                segments: vec![name()],
                args: vec![*left, *right],
            },
            4 => Forall {
                param: name(),
                body: Box::new(Sum { left, right }),
            },
            _ => Goal {
                goal: i,
                args: vec![*left, *right],
            },
        };
    }
    ScopedType { ty }
}

fn main() {
    let mut rows = 0;
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let row: Vec<u32> = line
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        let [word, mask, hits] = row[..] else {
            panic!("invalid witness")
        };
        assert_eq!(rows, word * 32 + mask);
        let store = Store(
            (0u32..5)
                .map(|x| {
                    let shift = x * x.saturating_sub(1) / 2;
                    let edges = (word >> shift) & ((1 << x) - 1);
                    (edges != 0).then(|| candidate(edges, mask + x))
                })
                .collect(),
        );
        let roots = candidate(mask, word);
        for i in 0..5 {
            assert_eq!(
                solver::found(&store, &roots, i),
                hits & (1 << i) != 0,
                "{word} {mask} {i}"
            );
        }
        rows += 1;
    }
    assert_eq!(rows, 32768);
}
