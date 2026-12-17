//! Supply a small residual language to the extracted scope operations.
use std::collections::HashMap;
use std::io::{self, BufRead};
use std::rc::Rc;

#[derive(Clone)]
enum Value {
    Atom(String),
    Pair(Rc<Value>, Rc<Value>),
    CaseSplit {
        use_left: bool,
        left_payload: String,
        left: Rc<Value>,
        right_payload: String,
        right: Rc<Value>,
    },
}

enum Control {
    Equal(Value, Value, Scope),
    Bool(bool),
}

enum Frame {
    Restore {
        left: String,
        right: String,
        prior_left: Option<String>,
        prior_right: Option<String>,
        scope: Scope,
    },
}

struct Engine {
    reverse_inner: bool,
    frames: Vec<Frame>,
    names: Vec<Names>,
}

include!("production.rs");

fn parse(input: &mut std::str::Chars<'_>) -> Value {
    match input.next().unwrap() {
        'p' => Value::Pair(Rc::new(parse(input)), Rc::new(parse(input))),
        side @ ('l' | 'r') => {
            let id = input.next().unwrap().to_string();
            let arm = Rc::new(parse(input));
            let unused = Rc::new(Value::Atom(String::from("unused")));
            let (left, right) = if side == 'l' {
                (arm, unused)
            } else {
                (unused, arm)
            };
            Value::CaseSplit {
                use_left: side == 'l',
                left_payload: if side == 'l' {
                    id.clone()
                } else {
                    "absent".into()
                },
                right_payload: if side == 'r' { id } else { "absent".into() },
                left,
                right,
            }
        }
        c if c.is_ascii_digit() => Value::Atom(c.to_string()),
        _ => panic!("bad residual"),
    }
}

fn check(e: &mut Engine, left: &Value, right: &Value, scope: Scope) -> bool {
    match (left, right) {
        (Value::Atom(x), Value::Atom(y)) => {
            let (a, b) = e.maps(scope);
            atom_eq_under(x, y, a, b)
        }
        (Value::Pair(a, b), Value::Pair(c, d)) => check(e, a, c, scope) && check(e, b, d, scope),
        (Value::CaseSplit { use_left: a, .. }, Value::CaseSplit { use_left: b, .. }) if a == b => {
            let Control::Equal(x, y, inner) = e.branch(left, right, *a, scope) else {
                panic!()
            };
            let answer = if e.reverse_inner {
                check(
                    e,
                    &y,
                    &x,
                    Scope {
                        swapped: !inner.swapped,
                        ..inner
                    },
                )
            } else {
                check(e, &x, &y, inner)
            };
            let Control::Bool(answer) = e.restore(answer) else {
                panic!()
            };
            answer
        }
        _ => false,
    }
}

fn main() {
    let mut count = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let [a, b, same, next]: [&str; 4] = line.split(' ').collect::<Vec<_>>().try_into().unwrap();
        let (mut a, mut b) = (a.chars(), b.chars());
        let (x, y) = (parse(&mut a), parse(&mut b));
        assert!(a.next().is_none() && b.next().is_none());
        for (swapped, reverse_inner) in [(false, false), (true, false), (false, true), (true, true)]
        {
            let mut e = Engine {
                reverse_inner,
                frames: Vec::new(),
                names: vec![Names::default()],
            };
            let answer = check(&mut e, &x, &y, Scope { index: 0, swapped });
            assert_eq!(answer, same.parse::<bool>().unwrap(), "{line}");
            let env = &e.names[0];
            assert_eq!(env.fresh, next.parse::<usize>().unwrap(), "{line}");
            assert!(
                env.left.is_empty() && env.right.is_empty() && e.frames.is_empty(),
                "{line}"
            );
        }
        count += 1;
    }
    assert_eq!(count, 29_241);
}
