//! Model shell identities by the slot positions passed to the constructor.
//! The shared planner and both spine operations come from the compiler.
use std::collections::BTreeSet;
use std::io::{self, BufRead};
use std::ops::Range;

type Routed = usize;
enum Type<P> {
    Unit { index: P },
    Param(P),
    Product { left: Box<Self>, right: Box<Self> },
}

type QualifiedTypeName = String;
type FacadeUse = ();
type FacadeUseId = usize;
#[derive(Debug, PartialEq)]
struct FacadeShellId(Vec<usize>);
#[derive(PartialEq)]
enum FacadeKind {
    Product,
}

fn select_semantic_keys_from_facade_slots(
    slots: &[FacadeUseId],
    _: &[FacadeUse],
    _: &BTreeSet<QualifiedTypeName>,
) -> Vec<usize> {
    slots.to_vec()
}

impl FacadeShellId {
    fn kind(&self) -> FacadeKind {
        FacadeKind::Product
    }

    fn ordered_keys(&self) -> &[usize] {
        &self.0
    }

    fn new(_: FacadeKind, keys: Vec<usize>) -> Self {
        Self(keys)
    }
}

struct Id(usize);
impl Id {
    fn index(&self) -> usize {
        self.0
    }
}
enum BoundaryCallableHeadStage {
    Type {},
    Value { slots: Vec<Id> },
}
enum CallableExecutionStage<'a> {
    Type {},
    Value(&'a CallableValueStageLayout),
}
struct Entry {
    head_stages: Vec<BoundaryCallableHeadStage>,
}
struct Execution<'a>(Vec<CallableExecutionStage<'a>>);
impl Execution<'_> {
    fn head_stages(&self) -> &[CallableExecutionStage<'_>] {
        &self.0
    }
}

include!("layout.rs");

fn check_domains(layout: &CallableValueStageLayout, expected: &str) {
    // Place an erased stage between two presentations with disjoint ids.
    let slots = |base| BoundaryCallableHeadStage::Value {
        slots: (0..layout.facade_slot_count)
            .map(|i| Id(base + 3 * i))
            .collect(),
    };
    let entry = Entry {
        head_stages: vec![slots(10), BoundaryCallableHeadStage::Type {}, slots(110)],
    };
    use CallableExecutionStage::*;
    let execution = Execution(vec![Value(layout), Type {}, Value(layout)]);
    let groups = checked(&entry, &execution);
    let n = layout.public_parameter_count();
    assert_eq!(groups.len(), n * 2);
    for (stage, batch) in [&groups[..n], &groups[n..]].into_iter().enumerate() {
        let mut got = "d".to_owned();
        for group in batch {
            got.push('|');
            let ids = group
                .iter()
                .map(|id| (id - 100 * stage).to_string())
                .collect::<Vec<_>>();
            got.push_str(&ids.join(","));
        }
        assert_eq!(got, expected);
    }
}

fn parse(input: &mut std::str::Bytes<'_>, cursor: &mut usize) -> Box<Type<Routed>> {
    let tag = input.next().unwrap();
    if tag == b'P' {
        let left = parse(input, cursor);
        let right = parse(input, cursor);
        return Box::new(Type::Product { left, right });
    }
    let index = *cursor;
    *cursor += 1;
    Box::new(match tag {
        b'T' => Type::Param(index),
        b'U' | b'Z' => Type::Unit { index },
        _ => panic!("invalid shape"),
    })
}

fn show(t: &Type<Routed>) -> String {
    match t {
        Type::Param(i) | Type::Unit { index: i } => i.to_string(),
        Type::Product { left, right } => format!("({},{})", show(left), show(right)),
    }
}

fn main() {
    let mut rows = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let [shape, cut, exposed, body, domains] = fields[..] else {
            panic!("{line}")
        };
        let mut input = shape.bytes();
        let ty = parse(&mut input, &mut 0);
        assert!(input.next().is_none());
        let arity = cut.parse().unwrap();
        let values = public(&ty, &if shape == "Z" { 0 } else { arity });
        let mut visible = "s".to_owned();
        for t in &values {
            visible.push_str(&format!("|{}", show(t)));
        }
        assert_eq!(visible, exposed, "{line}");

        let indices = (0..values.len()).collect::<Vec<_>>();
        let mut layout = CallableValueStageLayout::from_facade_function(
            &ty,
            arity,
            &indices,
            &[],
            &BTreeSet::new(),
        );
        check_domains(&layout, domains);
        let count = values.len();
        assert!(
            validate_function_execution_layout(&layout, count).is_ok(),
            "layout assertion failed for {line}"
        );
        assert!(validate_function_execution_layout(&layout, count + 1).is_err());
        for i in 0..layout.source_params.len() {
            layout.source_params[i].facade_slots.start += 1;
            assert!(validate_function_execution_layout(&layout, count).is_err());
            layout.source_params[i].facade_slots.start -= 1;
            let adapter = layout.source_params[i].adapter;
            layout.source_params[i].adapter = match adapter {
                CallableSourceParamAdapter::Identity => CallableSourceParamAdapter::UnitValue,
                _ => CallableSourceParamAdapter::Identity,
            };
            assert!(validate_function_execution_layout(&layout, count).is_err());
            layout.source_params[i].adapter = adapter;
        }
        assert_eq!(layout.body_abi_arity, arity);
        assert_eq!(layout.source_param_count, arity);
        assert_eq!(layout.facade_slot_count, values.len());
        assert_eq!(
            layout.facade_shell,
            (indices.len() > 1).then_some(FacadeShellId(indices))
        );
        let mut received = "b".to_owned();
        let mut position = 0;
        for param in layout.source_params {
            let range = param.facade_slots;
            assert_eq!(range.start, position);
            position = range.end;
            let cells = &values[range.clone()];
            let arg = match param.adapter {
                CallableSourceParamAdapter::UnitValue => {
                    assert!(cells.is_empty() && param.product_shell.is_none());
                    "u".to_owned()
                }
                CallableSourceParamAdapter::Identity => {
                    assert!(param.product_shell.is_none() && cells.len() == 1);
                    show(cells[0])
                }
                CallableSourceParamAdapter::RightNest => {
                    assert!(cells.len() >= 2);
                    assert_eq!(param.product_shell, Some(FacadeShellId(range.collect())));
                    let mut xs = cells.iter().rev();
                    let last = show(xs.next().unwrap());
                    xs.fold(last, |tail, x| format!("({},{tail})", show(x)))
                }
            };
            received.push_str(&format!("|{arg}"));
        }
        assert_eq!(position, values.len());
        assert_eq!(received, body, "{line}");
        rows += 1;
    }
    assert_eq!(rows, 5172);
}
