//! The extracted classifier reads only paths, calls, function parameters and argument tags.
//! Vary the spelling and shape of computations that must remain opaque.
use std::io::{self, BufRead};
use std::str::SplitWhitespace;

type Prime = usize;

mod ast {
    #[derive(Debug, PartialEq)]
    pub struct Param<P> {
        pub slot: P,
        pub name: String,
    }

    #[derive(Debug, PartialEq)]
    pub enum SignatureParam<P> {
        Value(Param<P>),
        Type(P),
    }

    #[derive(Debug, PartialEq)]
    pub struct Signature<P> {
        pub params: Vec<SignatureParam<P>>,
        pub groups: Vec<()>,
    }
}

#[derive(Debug, PartialEq)]
enum CallArg<P> {
    Type(P),
    Value(Expr<P>),
}

#[derive(Debug, PartialEq)]
enum Expr<P> {
    Path {
        segments: Vec<String>,
    },
    Call {
        callee: Box<Self>,
        args: Vec<CallArg<P>>,
    },
    FnExpr {
        sig: ast::Signature<P>,
        body: Box<Self>,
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
    Other(P),
}

use ast::{Param, Signature, SignatureParam};
use std::collections::HashMap;

#[derive(Default)]
struct Query {
    either_tail_captures: HashMap<*const Expr<Prime>, bool>,
}

include!("classifier.rs");

fn apply(path: &[&str], args: Vec<CallArg<Prime>>) -> Expr<Prime> {
    let segments = path.iter().map(|name| name.to_string()).collect();
    Expr::Call {
        callee: Box::new(Expr::Path { segments }),
        args,
    }
}

fn operand(tag: &str, tokens: &mut SplitWhitespace<'_>) -> Expr<Prime> {
    use CallArg::{Type, Value};
    let pair = &["__pair__"];
    let component = |items: &mut SplitWhitespace<'_>| operand(items.next().unwrap(), items);
    let fields = || {
        vec![
            Type(0),
            Type(1),
            Value(Expr::Other(10)),
            Value(Expr::Other(11)),
        ]
    };
    match tag {
        "p" => apply(
            pair,
            vec![
                Type(0),
                Type(1),
                Value(component(tokens)),
                Value(component(tokens)),
            ],
        ),
        "w" => apply(pair, vec![Type(0), Type(1), Value(component(tokens))]),
        "1" => apply(&["other", "__pair__"], fields()),
        "2" => apply(&["other"], fields()),
        "3" => apply(pair, vec![Value(Expr::Other(10)), Value(Expr::Other(11))]),
        "4" => apply(
            pair,
            vec![
                Type(0),
                Value(Expr::Other(10)),
                Type(1),
                Value(Expr::Other(11)),
            ],
        ),
        "5" => Expr::Call {
            callee: Box::new(Expr::Other(12)),
            args: fields(),
        },
        "6" => apply(&["__pair__", "other"], fields()),
        "7" => apply(&[], fields()),
        "20" | "21" | "22" => Expr::Path {
            segments: match tag {
                "20" => vec!["tail".into()],
                "21" => vec!["other".into()],
                _ => vec!["lib".into(), "tail".into()],
            },
        },
        "23" => function("(payload)", Expr::Other(23)),
        "24" => apply(&["factory"], vec![]),
        _ => Expr::Other(tag.parse().unwrap()),
    }
}

fn number(tokens: &mut SplitWhitespace<'_>) -> usize {
    tokens.next().unwrap().parse().unwrap()
}

fn function(signature: &str, body: Expr<Prime>) -> Expr<Prime> {
    let params = signature
        .strip_prefix('(')
        .unwrap()
        .strip_suffix(')')
        .unwrap()
        .split(',')
        .filter(|p| !p.is_empty())
        .map(|p| match p {
            "*" => ast::SignatureParam::Type(0),
            _ => ast::SignatureParam::Value(ast::Param {
                slot: 0,
                name: p.into(),
            }),
        })
        .collect();
    Expr::FnExpr {
        sig: ast::Signature {
            params,
            groups: vec![()],
        },
        body: Box::new(body),
    }
}

fn arguments(tokens: &mut SplitWhitespace<'_>) -> Vec<CallArg<Prime>> {
    (0..number(tokens))
        .map(|i| match tokens.next().unwrap() {
            "t" => CallArg::Type(i),
            tag => CallArg::Value(operand(tag, tokens)),
        })
        .collect()
}

fn candidate(mut tokens: SplitWhitespace<'_>, line: &str) -> bool {
    let params = tokens.next().unwrap();
    let name = tokens.next().unwrap().split('.').collect::<Vec<_>>();
    let body = apply(&name, arguments(&mut tokens));
    let mut handler = function(params, body);
    let actual = immediate_either_continuation(&handler);
    match tokens.next().unwrap() {
        "-" => assert!(actual.is_none(), "{line}"),
        binder => {
            let left = operand(tokens.next().unwrap(), &mut tokens);
            let right = operand(tokens.next().unwrap(), &mut tokens);
            assert_eq!(actual, Some((binder, &left, &right)), "{line}");
        }
    }
    assert!(tokens.next().is_none(), "{line}");
    let accepted = actual.is_some();
    if accepted {
        let Expr::FnExpr { sig, .. } = &mut handler else {
            unreachable!()
        };
        sig.groups.push(());
        assert!(immediate_either_continuation(&handler).is_none(), "{line}");
    }
    accepted
}

fn check(line: &str) {
    let mut tokens = line.split_whitespace();
    let name = tokens.next().unwrap();
    let types = number(&mut tokens);
    let arity = number(&mut tokens);
    assert_eq!(
        intrinsic_arity(name),
        (arity > 0).then_some((types, arity)),
        "{line}"
    );
    let args = arguments(&mut tokens);
    let observed = classify_intrinsic(name, &args);
    let answer = tokens.next().unwrap();
    if answer == "-" {
        assert!(observed.is_none(), "{line}");
    } else {
        let call = observed.unwrap_or_else(|| panic!("{line}"));
        let n = answer.parse::<usize>().unwrap();
        assert_eq!(call.type_part, &args[..n], "{line}");
        for i in 0..arity {
            let expected = operand(tokens.next().unwrap(), &mut tokens);
            assert_eq!(value_arg(call.value_part, i), Some(&expected), "{line}");
        }
        for i in arity..=3 {
            assert!(value_arg(call.value_part, i).is_none(), "{line}");
        }
    }
    assert!(tokens.next().is_none(), "{line}");
}

fn path(name: &str) -> Expr<Prime> {
    Expr::Path {
        segments: name.split('.').map(str::to_owned).collect(),
    }
}

fn component(code: &str) -> Expr<Prime> {
    let Some((outer, x)) = code.split_once(':') else {
        return path(code);
    };
    match outer {
        "let" => Expr::Let {
            name: "tail".into(),
            value: Box::new(path(x)),
            body: Box::new(path("tail")),
        },
        "callee" => Expr::Call {
            callee: Box::new(path(x)),
            args: vec![CallArg::Type(0)],
        },
        "arg" => apply(&["f"], vec![CallArg::Type(0), CallArg::Value(path(x))]),
        params => function(params, path(x)),
    }
}

fn chain(name: &str, left: Expr<Prime>, right: Expr<Prime>) -> Expr<Prime> {
    let args = vec![
        path(name),
        function("(payload)", left),
        function("(payload)", right),
    ];
    function(
        &format!("({name})"),
        apply(
            &["__either__"],
            args.into_iter().map(CallArg::Value).collect(),
        ),
    )
}

fn scope(line: &str) {
    let fields = line.split_whitespace().collect::<Vec<_>>();
    let [name, a, b, c, outer, inner] = fields.as_slice() else {
        panic!("{line}")
    };
    let nested = chain(name, component(a), component(b));
    let root = chain(
        "tail",
        Expr::Seq {
            value: Box::new(nested),
            body: Box::new(path(c)),
        },
        Expr::Other(0),
    );
    let (_, Expr::FnExpr { body, .. }, _) = immediate_either_continuation(&root).unwrap() else {
        panic!("{line}")
    };
    let Expr::Seq { value, .. } = &**body else {
        panic!("{line}")
    };
    let expected = [
        (&root, outer.parse::<bool>().unwrap()),
        (&**value, inner.parse::<bool>().unwrap()),
    ];
    for order in [[0, 1], [1, 0]] {
        let mut cache = Query::default();
        let mut scanned_outer = false;
        for i in order.into_iter().chain([0, 1]) {
            let (node, answer) = expected[i];
            assert_eq!(cache.either_tail_is_captured(node), answer, "{line}");
            scanned_outer |= i == 0;
            let rows = if scanned_outer {
                &expected[..]
            } else {
                &expected[1..]
            };
            assert_eq!(cache.either_tail_captures.len(), rows.len(), "{line}");
            for &(child, captured) in rows {
                assert_eq!(
                    cache.either_tail_captures.get(&std::ptr::from_ref(child)),
                    Some(&captured),
                    "{line}"
                );
            }
        }
    }
}

fn main() {
    let mut scopes = 0;
    let mut cases = 0;
    let mut accepted = 0;
    let mut calls = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        if let Some(rest) = line.strip_prefix("scope ") {
            scopes += 1;
            scope(rest);
        } else if let Some(rest) = line.strip_prefix("tail ") {
            cases += 1;
            accepted += usize::from(candidate(rest.split_whitespace(), &line));
        } else {
            calls += 1;
            check(&line);
        }
    }
    assert_eq!(scopes, 2646);
    assert_eq!((calls, cases, accepted), (5610, 21600, 192));
    println!(
        "Verified {calls} argument lists and {cases} continuations ({accepted} eligible), {scopes} nested scopes."
    );
}
