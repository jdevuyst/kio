//! The comparison starts after alias unfolding and proof authentication.
//! Each edge has a distinct identity. A blocked head is a neutral binding
//! in a reflected value and an unresolved view in a projected one.
use std::{io, sync::Arc};

#[derive(Clone, Copy, PartialEq)]
enum ComptimeBuiltin {
    TypeForallPrefixFold,
    TypeProductSpineFold,
    TypeSumSpineFold,
    TypeArgsFold,
    TypeDisplay,
    TypeShortName,
    TypeHostConverters,
    TermFn,
    TermHostConvert,
    TermSpecialize,
    Fill,
    FillResult,
}

mod reflection_bindings {
    pub enum TypeChild {
        Left,
        Right,
        Argument(usize),
    }
    pub enum VariableMeaning {
        Neutral(()),
    }
    pub struct Variable {
        pub meaning: VariableMeaning,
    }
}

#[derive(Clone)]
struct Environment(bool);
impl Environment {
    fn get(&self, name: &str) -> Option<reflection_bindings::Variable> {
        (self.0 && name == "pending").then_some(reflection_bindings::Variable {
            meaning: reflection_bindings::VariableMeaning::Neutral(()),
        })
    }
}

enum Type {
    Product {
        left: Node,
        right: Node,
    },
    Sum {
        left: Node,
        right: Node,
    },
    Forall {
        variable: usize,
        body: Node,
    },
    Path {
        segments: Vec<String>,
        args: Vec<Node>,
    },
    Unit,
    Infer {},
    Function {},
}

#[derive(Clone)]
struct Node {
    id: usize,
    environment: Environment,
    head: Arc<Type>,
}

impl Node {
    fn for_type_observation(&self, _: &(), _: &EvalCtx<'_>) -> Option<std::borrow::Cow<'_, Self>> {
        Some(std::borrow::Cow::Borrowed(self))
    }

    fn read(input: &[u8], id: usize) -> Self {
        let child = |offset| Self::read(b"a", id + offset);
        let tail = || Self::read(&input[1..], id + 4);
        let head = match input[0] {
            b'a' => Type::Unit,
            b'u' => Type::Path {
                segments: vec!["pending".into()],
                args: vec![],
            },
            b'e' => Type::Path {
                segments: vec!["empty".into()],
                args: vec![],
            },
            b'p' => Type::Path {
                segments: vec!["family".into()],
                args: vec![child(3), child(1), child(2)],
            },
            b'x' => Type::Product {
                left: child(1),
                right: tail(),
            },
            b's' => Type::Sum {
                left: child(1),
                right: tail(),
            },
            b'b' => Type::Forall {
                variable: id + 1,
                body: tail(),
            },
            _ => panic!("invalid view"),
        };
        Self {
            id,
            environment: Environment(input[0] == b'u'),
            head: Arc::new(head),
        }
    }

    fn as_type(&self) -> &Type {
        &self.head
    }

    fn child(&self, edge: reflection_bindings::TypeChild) -> Self {
        use reflection_bindings::TypeChild::*;
        match (self.as_type(), edge) {
            (Type::Product { left, .. } | Type::Sum { left, .. }, Left) => left.clone(),
            (Type::Product { right, .. } | Type::Sum { right, .. }, Right) => right.clone(),
            (Type::Path { args, .. }, Argument(i)) => args[i].clone(),
            _ => panic!("bad edge"),
        }
    }

    fn open_forall(&self) -> Option<(usize, Self)> {
        match self.as_type() {
            Type::Forall { variable, body } => Some((*variable, body.clone())),
            _ => None,
        }
    }
}

type EvalCtx<'a> = &'a ();
type ReflectedType = Node;
fn unfold_reflected_carrier(node: &Node, _: &EvalCtx<'_>) -> Node {
    node.clone()
}
fn has_neutral_type_reference(_: &Node) -> bool {
    unreachable!()
}

mod error {
    pub type Error = ();
}

mod pass {
    pub mod typecheck_core {
        pub mod apply {
            pub mod fills {
                pub(crate) use crate::views::*;
            }
        }
    }
}

mod views {
    use super::*;
    pub(crate) type MarkedComptimeProof = ();
    pub(crate) type ProjectedValue = Node;
    pub(crate) enum ProjectedTypeView {
        Forall { variable: usize, body: Node },
        Product { left: Node, right: Node },
        Sum { left: Node, right: Node },
        Other,
    }
    pub(crate) fn projected_type_view(_: &(), node: &Node) -> Result<ProjectedTypeView, ()> {
        use ProjectedTypeView::*;
        if node.environment.0 {
            return Err(());
        }
        Ok(match node.as_type() {
            Type::Product { left, right } => Product {
                left: left.clone(),
                right: right.clone(),
            },
            Type::Sum { left, right } => Sum {
                left: left.clone(),
                right: right.clone(),
            },
            Type::Forall { variable, body } => Forall {
                variable: *variable,
                body: body.clone(),
            },
            _ => Other,
        })
    }
    pub(crate) fn projected_type_arguments(_: &(), node: &Node) -> Result<Option<Vec<Node>>, ()> {
        if node.environment.0 {
            return Ok(None);
        }
        Ok(Some(match node.as_type() {
            Type::Path { args, .. } => args.clone(),
            _ => vec![],
        }))
    }
}

enum Value {
    ReflType(Node),
    ReflTypeVar(usize),
    Projected(Arc<Node>),
    Mark,
    Unit,
}
fn is_reflection_proof(v: &Value) -> bool {
    matches!(v, Value::Mark)
}
fn marked_comptime_proof_from_value(v: &Value) -> Option<&()> {
    is_reflection_proof(v).then_some(&())
}

include!("walk.rs");

fn check(query: ComptimeBuiltin, node: &Node, projected: bool) -> String {
    let typ = if projected {
        projected_value(node.clone())
    } else {
        Value::ReflType(node.clone())
    };
    let mut args = vec![typ, Value::Unit, Value::Unit];
    if projected {
        args.insert(0, Value::Mark);
    }
    let Some(batch) = reflection::primitive_type_fold_items(query, &args, &&()) else {
        return "pending".into();
    };
    let id = |value: Value, variable: bool| match value {
        Value::ReflTypeVar(id) if variable => id.to_string(),
        Value::ReflType(n) if !variable && !projected => n.id.to_string(),
        Value::Projected(n) if !variable && projected => n.id.to_string(),
        _ => panic!("wrong carrier"),
    };
    let binders = query == ComptimeBuiltin::TypeForallPrefixFold;
    let items = batch
        .items
        .into_iter()
        .map(|v| id(v, binders))
        .collect::<Vec<_>>();
    let suffix = batch
        .remainder
        .map_or_else(|| "-".to_owned(), |v| id(v, false));
    format!("{}/{}", items.join(","), suffix)
}

fn main() {
    use ComptimeBuiltin::*;
    let mut count = 0;
    for line in io::stdin().lines() {
        let line = line.unwrap();
        let mut columns = line.split_whitespace();
        let key = columns.next().unwrap();
        let node = Node::read(key.as_bytes(), 1);
        for query in [
            TypeProductSpineFold,
            TypeSumSpineFold,
            TypeForallPrefixFold,
            TypeArgsFold,
        ] {
            let expected = columns.next().unwrap();
            for projected in [false, true] {
                assert_eq!(
                    check(query, &node, projected),
                    expected,
                    "{key}, projected={projected}"
                );
                count += 1;
            }
        }
        assert_eq!(columns.next(), None);
    }
    assert_eq!(count, 11648);
}
