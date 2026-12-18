//! Compare the production analyzer with the two Lean judgments.
//! The concrete names below make a shadowed, unsafe local distinguishable
//! from a pure declaration of the same name.
use std::io::{self, BufRead};
use std::str::SplitWhitespace;

trait Phase {}
impl Phase for () {}
type PathSegment = String;

struct Params(String);

impl Params {
    fn value_param_names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.0.as_str())
    }
}

struct Arm<P> {
    param: String,
    body: Expr<P>,
}

enum CallArg<P> {
    Type(()),
    Value(Expr<P>),
}

enum Expr<P> {
    Path {
        segments: Vec<String>,
    },
    Unit {},
    StrLit {},
    IntLit {},
    FloatLit {},
    BoolLit {},
    FnExpr {
        sig: Params,
        body: Box<Self>,
    },
    Call {
        callee: Box<Self>,
        args: Vec<CallArg<P>>,
    },
    Let {
        name: String,
        value: Box<Self>,
        body: Box<Self>,
    },
    Seq {
        value: Box<Self>,
        body: Box<Self>,
    },
    EnrichedTuple {
        items: Vec<Self>,
    },
    EnrichedProject {
        target: Box<Self>,
    },
    EnrichedFieldGet {
        target: Box<Self>,
    },
    EnrichedInject {
        payload: Box<Self>,
    },
    EnrichedMatch {
        scrutinee: Box<Self>,
        arms: Vec<Arm<P>>,
    },
    EnrichedConditional {
        cond: Box<Self>,
        then_branch: Box<Self>,
        else_branch: Box<Self>,
    },
    Other(P),
}

include!("analysis.rs");

fn declared(path: &[String]) -> bool {
    match path {
        [name] => name.starts_with('v'),
        [module, name] => module == "provider" && name == "local",
        _ => false,
    }
}

fn read(tokens: &mut SplitWhitespace<'_>, depth: usize, variant: bool) -> Expr<()> {
    use Expr::*;
    let next = |input: &mut SplitWhitespace<'_>| read(input, depth, variant);
    let inner = |input: &mut SplitWhitespace<'_>| read(input, depth + 1, variant);
    let name = || format!("v{depth}");
    match tokens.next().unwrap() {
        "literal" => {
            if variant {
                BoolLit {}
            } else {
                Unit {}
            }
        }
        "ref" => {
            let i: usize = tokens.next().unwrap().parse().unwrap();
            let segments = if i < depth {
                vec![format!("v{}", depth - i - 1)]
            } else {
                match i - depth {
                    0 => vec![name()],
                    1 => vec!["external".into()],
                    2 => vec!["provider".into(), "local".into()],
                    3 => vec!["provider".into(), "remote".into()],
                    _ => unreachable!(),
                }
            };
            Path { segments }
        }
        "fn" => FnExpr {
            sig: Params(name()),
            body: Box::new(inner(tokens)),
        },
        "call" => Call {
            callee: Box::new(next(tokens)),
            args: if variant {
                vec![
                    CallArg::Type(()),
                    CallArg::Value(next(tokens)),
                    CallArg::Type(()),
                ]
            } else {
                vec![CallArg::Value(next(tokens))]
            },
        },
        "bind" => Let {
            name: name(),
            value: Box::new(next(tokens)),
            body: Box::new(inner(tokens)),
        },
        "seq" => Seq {
            value: Box::new(next(tokens)),
            body: Box::new(next(tokens)),
        },
        "pair" => EnrichedTuple {
            items: vec![next(tokens), next(tokens)],
        },
        "project" => {
            let target = Box::new(next(tokens));
            if variant {
                EnrichedProject { target }
            } else {
                EnrichedFieldGet { target }
            }
        }
        "inject" => EnrichedInject {
            payload: Box::new(next(tokens)),
        },
        "cases" => EnrichedMatch {
            scrutinee: Box::new(next(tokens)),
            arms: (0..2)
                .map(|_| Arm {
                    param: name(),
                    body: inner(tokens),
                })
                .collect(),
        },
        "cond" => EnrichedConditional {
            cond: Box::new(next(tokens)),
            then_branch: Box::new(next(tokens)),
            else_branch: Box::new(next(tokens)),
        },
        "unknown" => Other(()),
        tag => panic!("unexpected tag {tag}"),
    }
}

fn main() {
    let mut count = 0;
    for row in io::stdin().lock().lines() {
        let row = row.unwrap();
        for variant in [false, true] {
            let mut tokens = row.split_whitespace();
            let weak = tokens.next().unwrap().parse::<bool>().unwrap();
            let strong = tokens.next().unwrap().parse::<bool>().unwrap();
            let expr = read(&mut tokens, 0, variant);
            assert!(tokens.next().is_none());
            assert_eq!(evaluation_is_pure(&expr, declared), weak, "{row}");
            let mut scope = Vec::new();
            assert_eq!(
                analyze(&expr, Proof::CapabilityFree, &declared, &mut scope),
                strong,
                "{row}"
            );
            assert!(scope.is_empty(), "{row}");
        }
        count += 1;
    }
    assert!(count > 0);
    println!("Compared both purity queries on {count} expressions with two encodings each.");
}
