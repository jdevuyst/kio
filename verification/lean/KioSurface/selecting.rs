//! Inputs to the production selection branch after qualification and unfolding.
mod ast {
    pub trait Phase {}
    pub type Lowered = ();
    impl Phase for () {}
    #[derive(Clone)]
    pub enum Type<P: Phase> {
        Unit {},
        Bottom {},
        Infer {},
        Goal { args: Vec<Self>, phase: P },
        Path { args: Vec<Self> },
        Function { param: Box<Self>, ret: Box<Self> },
        Product { left: Box<Self>, right: Box<Self> },
        Sum { left: Box<Self>, right: Box<Self> },
        Forall { body: Box<Self> },
    }
}

type Ty = ast::Type<()>;
struct Selecting {
    next_candidate: usize,
    probe: Option<()>,
    result_context: Option<()>,
    call: Call,
    candidates: Vec<CallArgRef>,
    value_slots: usize,
}
struct Call {
    immediate_lambda: Option<()>,
    shape: Shape,
    macro_stages: Option<Stages>,
    call_site: Site,
}
struct Shape {
    has_value_layer: bool,
}
struct Site {
    span: (),
}
struct Stages {
    remaining: Vec<()>,
}
enum CallArgRef {
    Value(()),
    Explicit,
}
include!("branch.rs");

fn state(n: usize) -> Selecting {
    let mut candidates: Vec<_> = (0..((n >> 6) % 4)).map(|_| CallArgRef::Value(())).collect();
    if n & 256 != 0 {
        candidates.push(CallArgRef::Explicit);
    }
    Selecting {
        next_candidate: n & 1,
        probe: (n & 2 != 0).then_some(()),
        result_context: (n & 4 != 0).then_some(()),
        call: Call {
            immediate_lambda: (n & 16 != 0).then_some(()),
            shape: Shape {
                has_value_layer: n & 8 == 0,
            },
            macro_stages: (n & 32 != 0).then_some(Stages {
                remaining: vec![(); 2],
            }),
            call_site: Site { span: () },
        },
        candidates,
        value_slots: if n & 512 == 0 { 3 } else { 1 },
    }
}

fn main() {
    use ast::Type::*;
    let u = Unit {};
    let b = Bottom {};
    let i = Infer {};
    let g = Goal {
        args: vec![],
        phase: (),
    };
    let var = Path { args: vec![] };
    let all = |body: Ty| Forall {
        body: Box::new(body),
    };
    let arrow = |x: &Ty, y: &Ty| Function {
        param: Box::new(x.clone()),
        ret: Box::new(y.clone()),
    };
    let poly = all(arrow(&var, &var));
    let views = [
        None,
        Some(u.clone()),
        Some(g.clone()),
        Some(i.clone()),
        Some(poly.clone()),
        Some(all(arrow(&g, &u))),
        Some(all(arrow(&u, &i))),
        Some(all(Product {
            left: u.clone().into(),
            right: g.clone().into(),
        })),
        Some(all(Sum {
            left: i.clone().into(),
            right: b.clone().into(),
        })),
        Some(all(Path {
            args: vec![g.clone()],
        })),
        Some(all(all(Path {
            args: vec![i.clone()],
        }))),
        Some(all(arrow(&g, &g))),
        Some(all(poly.clone())),
        Some(arrow(&u, &u)),
        Some(all(Product {
            left: i.clone().into(),
            right: g.clone().into(),
        })),
        Some(all(Sum {
            left: u.clone().into(),
            right: b.into(),
        })),
        Some(Product {
            left: u.clone().into(),
            right: poly.clone().into(),
        }),
        Some(Product {
            left: g.clone().into(),
            right: poly.clone().into(),
        }),
        Some(arrow(&poly, &i)),
        Some(Path {
            args: vec![poly.clone()],
        }),
    ];
    let heads = [g, poly, u];
    let mut rows = std::io::stdin().lines();
    for n in 0..1024 {
        let mut selecting = state(n);
        for (index, head) in heads.iter().enumerate() {
            let row = rows.next().unwrap().unwrap();
            for empty in [false, true] {
                if n & 32 == 0 {
                    selecting.call.macro_stages = empty.then_some(Stages { remaining: vec![] });
                }
                let choices: String = views
                    .iter()
                    .map(|v| {
                        if call::decide(&selecting, head, v).unwrap() {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect();
                assert_eq!(row, format!("{n} {index} {choices}"));
            }
        }
    }
    assert!(rows.next().is_none());
}
