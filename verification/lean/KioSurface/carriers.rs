//! Feed the compiler flat application vectors, independently of the
//! binary application trees from which Lean computes the expected shape.
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::io::{self, BufRead};

mod span {
    #[derive(Clone, Debug, Eq, PartialEq)]
    pub struct Span(usize, usize);
    impl Span {
        pub fn new(a: usize, b: usize) -> Self {
            Self(a, b)
        }
    }
}

type FnTypeCapabilities = ();

#[derive(Clone, Debug, Eq, PartialEq)]
enum Kind {
    Star,
    Arrow(Box<Kind>, Box<Kind>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct QualifiedTypeName;
impl QualifiedTypeName {
    fn name(&self) -> &str {
        "Triple"
    }
    fn module_segments(&self) -> &[String] {
        &[]
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialOrd, PartialEq)]
struct FacadeBinderId(usize);
impl FacadeBinderId {
    fn from_index(i: usize) -> Self {
        Self(i)
    }
    fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ValueUseId(usize);
impl ValueUseId {
    fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FacadeBinder {
    name: String,
    kind: Kind,
    span: span::Span,
}

include!("planner.rs");

struct Input<'a> {
    plan: ValuePlan,
    spellings: Vec<&'a str>,
    rest: &'a str,
}

impl<'a> Input<'a> {
    fn pop(&mut self) -> u8 {
        let (byte, rest) = self.rest.split_at(1);
        self.rest = rest;
        byte.as_bytes()[0]
    }

    fn ty(&mut self) -> ValueUseId {
        let start = self.rest;
        let node = match self.pop() {
            b'0' => ValueUse::Unit,
            b'1' => ValueUse::Bottom,
            b'2' => ValueUse::Bound(FacadeBinderId(3)),
            b'3' => ValueUse::Nominal(QualifiedTypeName),
            b'b' => ValueUse::Bound(FacadeBinderId((self.pop() - b'0') as usize)),
            b'q' => ValueUse::Forall {
                binder: FacadeBinderId((self.pop() - b'0') as usize),
                result: self.ty(),
            },
            b'a' => {
                assert_eq!(self.pop(), b'a');
                assert_eq!(self.pop(), b'a');
                ValueUse::Apply {
                    constructor: self.ty(),
                    args: vec![self.ty(), self.ty(), self.ty()],
                }
            }
            b'p' => ValueUse::Product {
                left: self.ty(),
                right: self.ty(),
            },
            b's' => ValueUse::Sum {
                left: self.ty(),
                right: self.ty(),
            },
            b'f' => ValueUse::Function {
                domain: self.ty(),
                result: self.ty(),
                caps: (),
            },
            _ => panic!("invalid carrier input"),
        };
        // Share leaves in the input DAG. A reused node still contributes
        // one capture per occurrence in a dependent context.
        if matches!(
            node,
            ValueUse::Unit | ValueUse::Bottom | ValueUse::Nominal(_) | ValueUse::Bound(_)
        ) && let Some(i) = self.plan.uses.iter().position(|n| *n == node)
        {
            return ValueUseId(i);
        }
        self.spellings.push(&start[..start.len() - self.rest.len()]);
        self.plan.push(node)
    }

    fn capture(&self, c: &ValueCapture) -> String {
        let name = |id: &ValueUseId| self.spellings[id.index()];
        match c {
            ValueCapture::Use(id) => name(id).into(),
            ValueCapture::ApplicationPrefix { constructor, args } => {
                format!(
                    "{}{}{}",
                    "a".repeat(args.len()),
                    name(constructor),
                    args.iter().map(name).collect::<String>()
                )
            }
        }
    }
}

fn check(
    arity: usize,
    input: &str,
    key: &str,
    fields: &str,
    families: &mut rust_stage::Identities,
) {
    let mut parser = Input {
        plan: ValuePlan {
            uses: Vec::new(),
            source_uses: Vec::new(),
            binders: (0..4)
                .map(|_| FacadeBinder {
                    name: "T".into(),
                    kind: Kind::Star,
                    span: span::Span::new(0, 0),
                })
                .collect(),
            ambient: vec![FacadeBinderId(3)],
            root: ValueUseId(0),
        },
        spellings: Vec::new(),
        rest: input,
    };
    parser.plan.binders[0].kind = (0..arity).fold(Kind::Star, |k, _| {
        Kind::Arrow(Box::new(Kind::Star), Box::new(k))
    });
    parser.plan.root = parser.ty();
    assert!(parser.rest.is_empty());
    let shaped = parser
        .plan
        .stage_shape(parser.plan.root, |_| {
            Ok::<_, ()>((0..3).fold(Kind::Star, |k, _| {
                Kind::Arrow(Box::new(Kind::Star), Box::new(k))
            }))
        })
        .unwrap();
    families.compare(&parser.plan, &shaped.captures, input, key);
    let p = shaped.plan;
    let actual = p.identity(p.root, &p.ambient);
    assert_eq!(actual, key, "{input}");
    let captured = shaped
        .captures
        .iter()
        .map(|c| parser.capture(c))
        .collect::<Vec<_>>();
    assert_eq!(p.ambient.len(), captured.len(), "{input}");
    assert_eq!(format!("[{}]", captured.join(",")), fields, "{input}");
    let symbol = canonical_stage_symbol(&actual);
    let bytes = symbol.strip_prefix("KioForall_").unwrap().as_bytes();
    assert_eq!(bytes.len(), key.len() * 2);
    for (pair, byte) in bytes.chunks_exact(2).zip(key.bytes()) {
        assert_eq!(
            u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16),
            Ok(byte)
        );
    }
}

fn main() {
    let mut count = 0;
    let mut families = rust_stage::Identities::default();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<_> = line.split(' ').collect();
        assert_eq!(parts.len(), 4);
        check(
            parts[0].parse().unwrap(),
            parts[1],
            parts[2],
            parts[3],
            &mut families,
        );
        count += 1;
    }
    assert_eq!(count, 14403);
    families.finish();
    println!("Rust and Lean agree on {count} carrier shapes, captures and identities.");
}
