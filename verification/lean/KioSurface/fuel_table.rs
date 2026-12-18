// The extracted production walkers use these observation interfaces. A
// reflected type supplies the answer from alias resolution. A projected
// type still passes through the real projected-type walker.
use std::marker::PhantomData;

mod arguments;
mod inventory;

mod ast {
    pub type Lowered = ();
    pub enum Type<P> {
        Unit { meta: P },
        Bottom {},
        Goal {},
        Infer {},
        Function { param: Box<Self>, ret: Box<Self> },
        Product { left: Box<Self>, right: Box<Self> },
        Sum { left: Box<Self>, right: Box<Self> },
        Forall { body: Box<Self> },
        Path { args: Vec<Self> },
    }
}

use ast::{Lowered, Type};

struct Carrier {
    specialization: Type<Lowered>,
}

impl Type<Lowered> {
    fn ty(&self) -> &Self {
        self
    }
    fn as_type(&self) -> &Self {
        self
    }
}

enum ProjectedValueKind {
    Type(Carrier),
    CheckedRecipe(()),
}

struct Projected(ProjectedValueKind);

enum Value {
    Unit,
    Bool(bool),
    IntAtom((), ()),
    FloatAtom((), ()),
    StrAtom(()),
    CheckedTerm(()),
    DiagnosticText(()),
    ReflTypeVar(()),
    ReflTypeName {},
    ReflType(bool),
    ReflTypeArity(usize),
    Data(Data),
    EvalClosure {},
    StructuralRecur {},
    Primitive(()),
    NewtypeMember(()),
    Atom(()),
    CaseSplit {},
    Seq {},
    Stuck((), ()),
    StuckType((), ()),
    Projected(Projected),
}

struct Data(&'static str, Vec<Value>);

impl Data {
    fn structural_recur_identity(&self) -> Option<()> {
        (self.0 == "identity").then_some(())
    }
    fn incomplete_observation(&self) -> Option<()> {
        (self.0 == "incomplete").then_some(())
    }
    fn is_fills_capability(&self) -> bool {
        self.0 == "fills"
    }
    fn args(&self) -> &[Value] {
        &self.1
    }
}

struct EvalCtx<'a>(PhantomData<&'a ()>);

mod evaluator {
    use super::*;

    fn refl_type_measure(neutral: &bool, _: &EvalCtx<'_>, mode: FuelMeasureMode) -> Option<usize> {
        if *neutral {
            matches!(mode, FuelMeasureMode::Initial).then_some(1)
        } else {
            Some(3)
        }
    }

    include!("walkers.rs");
}
use evaluator::{descending_fuel_measure, fuel_measure, initial_fuel_measure};

fn seed(label: &str) -> Value {
    let projected = |specialization| {
        Value::Projected(Projected(ProjectedValueKind::Type(Carrier {
            specialization,
        })))
    };
    let scalar = || Type::Unit { meta: () };
    match label {
        "unit" => Value::Unit,
        "bool" => Value::Bool(true),
        "int" => Value::IntAtom((), ()),
        "float" => Value::FloatAtom((), ()),
        "str" => Value::StrAtom(()),
        "term" => Value::CheckedTerm(()),
        "diagnostic" => Value::DiagnosticText(()),
        "var" => Value::ReflTypeVar(()),
        "name" => Value::ReflTypeName {},
        "zero" => Value::ReflTypeArity(0),
        "arity" => Value::ReflTypeArity(4),
        "largest" => Value::ReflTypeArity(usize::MAX - 1),
        "overflow" => Value::ReflTypeArity(usize::MAX),
        "neutral" => Value::ReflType(true),
        "closed" => Value::ReflType(false),
        "hole" => projected(Type::Infer {}),
        "goal" => projected(Type::Goal {}),
        "open" => projected(Type::Product {
            left: Box::new(scalar()),
            right: Box::new(Type::Infer {}),
        }),
        "forall" => projected(Type::Forall {
            body: Box::new(Type::Function {
                param: Box::new(scalar()),
                ret: Box::new(Type::Bottom {}),
            }),
        }),
        "sum" => projected(Type::Sum {
            left: Box::new(scalar()),
            right: Box::new(scalar()),
        }),
        "path" => projected(Type::Path {
            args: vec![scalar(), Type::Goal {}, scalar()],
        }),
        "recipe" => Value::Projected(Projected(ProjectedValueKind::CheckedRecipe(()))),
        "callback" => Value::StructuralRecur {},
        "identity" => Value::Data(Data("identity", vec![])),
        "incomplete" => Value::Data(Data("incomplete", vec![])),
        "fills" => Value::Data(Data("fills", vec![])),
        "closure" => Value::EvalClosure {},
        "primitive" => Value::Primitive(()),
        "newtype" => Value::NewtypeMember(()),
        "atom" => Value::Atom(()),
        "case" => Value::CaseSplit {},
        "seq" => Value::Seq {},
        "stuck" => Value::Stuck((), ()),
        "stuckTy" => Value::StuckType((), ()),
        _ => panic!("missing witness {label}"),
    }
}

fn main() {
    inventory::check();
    arguments::check(std::env::args_os().nth(1).unwrap());
    let ctx = EvalCtx(PhantomData);
    for row in std::io::stdin().lines() {
        let row = row.unwrap();
        let label = row.split_once(' ').unwrap().0;
        let value = match label.split_once('/') {
            None => seed(label),
            Some((left, "")) => Value::Data(Data("ordinary", vec![seed(left)])),
            Some((left, right)) => Value::Data(Data("ordinary", vec![seed(left), seed(right)])),
        };
        let mut actual = label.to_string();
        for n in [
            initial_fuel_measure(&value, &ctx),
            fuel_measure(&value, &ctx),
        ]
        .into_iter()
        .chain(
            [(3, 3), (2, 4), (4, 2), (6, 6)]
                .map(|(root, current)| descending_fuel_measure(&value, current, root, &ctx)),
        ) {
            actual.push(' ');
            actual.push_str(&n.map_or_else(|| "-".into(), |n| n.to_string()));
        }
        assert_eq!(row, actual, "fuel mismatch for {label}");
    }
}
