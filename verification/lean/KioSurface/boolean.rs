use std::io;

enum Routed {}
enum Expr<P> {
    BoolLit { value: bool },
    LowBoundRef { name: String },
    LowClosureCall,
    Phase(P),
}

include!("classifier.rs");

fn expression(n: usize) -> Expr<Routed> {
    match n {
        0 | 1 => Expr::BoolLit { value: n == 1 },
        2..=4 => Expr::LowBoundRef {
            name: n.to_string(),
        },
        5 => Expr::LowClosureCall,
        _ => unreachable!(),
    }
}

fn main() {
    let mut rows = io::stdin().lines().map(Result::unwrap);
    for c in 0..6 {
        for l in 0..6 {
            for r in 0..6 {
                // Keep the two operands distinct even when their syntax agrees.
                let (test, yes, no) = (expression(c), expression(l), expression(r));
                let actual = match native_boolean(&test, &yes, &no) {
                    None => "if",
                    Some(NativeBoolean::Not) => "not",
                    Some(NativeBoolean::And(rhs)) if std::ptr::eq(rhs, &yes) => "and left",
                    Some(NativeBoolean::Or(rhs)) if std::ptr::eq(rhs, &no) => "or right",
                    _ => panic!("wrong operand at {c}/{l}/{r}"),
                };
                assert_eq!(rows.next().unwrap(), actual, "at {c}/{l}/{r}");
            }
        }
    }
    assert!(rows.next().is_none());
}
