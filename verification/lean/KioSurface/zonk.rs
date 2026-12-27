//! Compare the production traversal for compatible scopes. Input and
//! expected output use prefix trees. Rust stores a head and its spine.
use std::{collections::BTreeSet, io};
type Span = ();
type TypeGoalRef = usize;
type Lowered = ();
type Ty = ast::Type<Lowered>;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Meta {
    span: Span,
}
impl Meta {
    fn new(span: Span) -> Self {
        Self { span }
    }
}

mod ast {
    use super::*;
    pub trait Phase {}
    impl Phase for () {}
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub(crate) enum Type<P: Phase> {
        Goal {
            goal: usize,
            args: Vec<Self>,
            meta: Meta,
            ext: (),
        },
        Path {
            segments: [u8; 2],
            args: Vec<Self>,
            meta: Meta,
        },
        Unit {
            meta: Meta,
        },
        Bottom {
            meta: Meta,
        },
        Infer {
            phase: P,
        },
        Product {
            left: Box<Self>,
            right: Box<Self>,
            meta: Meta,
        },
        Sum {
            left: Box<Self>,
            right: Box<Self>,
            meta: Meta,
        },
        Function {
            param: Box<Self>,
            ret: Box<Self>,
            meta: Meta,
            abi_arity: usize,
            caps: (),
        },
        Forall {
            param: u8,
            body: Box<Self>,
            meta: Meta,
        },
    }
    impl<P: Phase> Type<P> {
        pub(crate) fn synth_path_segments(segments: [u8; 2], args: Vec<Self>, span: Span) -> Self {
            Self::Path {
                segments,
                args,
                meta: Meta::new(span),
            }
        }
        pub(super) fn as_type(&self) -> &Self {
            self
        }
        pub(super) fn requirement_source(&self) -> Option<&Arc<RequirementSource>> {
            None
        }
        pub(super) fn identity_is_canonical(&self) -> bool {
            true
        }
    }
}
use ast::Type;

#[derive(Debug)]
struct Error(&'static str);
impl Error {
    fn type_(_: Span, msg: &'static str) -> Self {
        Self(msg)
    }
}

#[derive(Clone)]
struct RigidScope;
impl RigidScope {
    fn with_lexical_forall(self, _: &u8) -> Self {
        self
    }
    fn merged(&self, _: &Self) -> Result<Self, ()> {
        Ok(Self)
    }
}

struct RawScopedType {
    ty: Ty,
    identity_canonical: bool,
    scope: RigidScope,
}
struct Store(Vec<Option<Ty>>);
struct GoalDelta;
// The comparison observes the resulting type. No input carries a
// diagnostic location, so there is no source to project or combine.
use std::sync::Arc;
enum RequirementSource {}
type Origin = Option<Arc<RequirementSource>>;
enum RequirementSlot {
    Left,
    Right,
    ArgumentFromEnd(usize),
}
impl RequirementSource {
    fn project(&self, _: RequirementSlot) -> Origin {
        match *self {}
    }
    fn split_origin(&self, _: Origin, _: Origin) -> Arc<Self> {
        match *self {}
    }
    fn append_arguments(&self, _: Vec<Origin>) -> Arc<Self> {
        match *self {}
    }
    fn with_components(&self, _: Vec<Origin>) -> Arc<Self> {
        match *self {}
    }
}
mod solver {
    use super::*;
    include!("solver.rs");

    impl Store {
        fn binding(&self, i: usize, _: Option<&GoalDelta>) -> Option<RawScopedType> {
            self.0[i].clone().map(|ty| RawScopedType {
                ty,
                identity_canonical: true,
                scope: RigidScope,
            })
        }
        pub(super) fn expand(&self, t: &Ty) -> Result<Ty, Error> {
            let mut seen = BTreeSet::new();
            let r = self.zonk_raw(t, &RigidScope, true, None, &mut seen, false, None)?;
            assert!(seen.is_empty());
            assert!(r.identity_canonical);
            Ok(r.ty)
        }
    }
}

fn parse(word: &str) -> Ty {
    fn expr(s: &mut std::str::Bytes<'_>) -> Ty {
        let meta = Meta::new(());
        let op = s.next().unwrap();
        match op {
            b'g' => Ty::Goal {
                goal: (s.next().unwrap() - b'0') as usize,
                args: vec![],
                meta,
                ext: (),
            },
            b't' | b'b' => Ty::Path {
                segments: [op, s.next().unwrap()],
                args: vec![],
                meta,
            },
            b'q' => Ty::Forall {
                param: 0,
                body: Box::new(expr(s)),
                meta,
            },
            b'u' => Ty::Unit { meta },
            b'v' => Ty::Bottom { meta },
            b'p' => Ty::Product {
                left: Box::new(expr(s)),
                right: Box::new(expr(s)),
                meta,
            },
            b's' => Ty::Sum {
                left: Box::new(expr(s)),
                right: Box::new(expr(s)),
                meta,
            },
            b'f' => Ty::Function {
                param: Box::new(expr(s)),
                ret: Box::new(expr(s)),
                meta,
                abi_arity: 1,
                caps: (),
            },
            b'a' => {
                let mut head = expr(s);
                match &mut head {
                    Ty::Goal { args, .. } | Ty::Path { args, .. } => args.push(expr(s)),
                    _ => panic!("invalid application"),
                }
                head
            }
            _ => panic!("bad node {op}"),
        }
    }
    let mut s = word.bytes();
    let t = expr(&mut s);
    assert_eq!(s.next(), None);
    t
}

fn main() {
    let mut seen = BTreeSet::new();
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let parts: Vec<_> = line.split_whitespace().collect();
        assert_eq!(parts.len(), 8);
        assert!(seen.insert(parts[..6].join(" ")));
        let store = Store(
            parts[..5]
                .iter()
                .map(|&s| (s != "-").then(|| parse(s)))
                .collect(),
        );
        let result = store.expand(&parse(parts[5])).unwrap();
        assert_eq!(result, parse(parts[6]), "{line}");
        assert_eq!(store.expand(&result).unwrap(), result, "{line}");
        let known = matches!(result, Ty::Forall { .. }) && !solver::type_contains_goal(&result);
        assert_eq!(known, parts[7].parse::<bool>().unwrap(), "{line}");
    }
    assert_eq!(seen.len(), 21609);
    let cycle = Store(vec![Some(parse("g1")), Some(parse("pg0u"))]);
    assert!(cycle.expand(&parse("g0")).unwrap_err().0.contains("cyclic"));
    let not_callable = Store(vec![Some(parse("u"))]);
    assert!(
        not_callable
            .expand(&parse("ag0v"))
            .unwrap_err()
            .0
            .contains("non-applicable")
    );
}
