//! Supply a deterministic handler to the extracted evaluator continuations.
use std::collections::HashMap;
use std::io::{self, BufRead};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Unit,
    Token(usize),
    Pair(Box<(Value, Value)>),
}

fn value_pair(left: Value, right: Value) -> Value {
    Value::Pair(Box::new((left, right)))
}

#[derive(Clone, PartialEq, Debug)]
struct Handler<'a>(&'a str);

enum EvalArgs {
    One([Value; 1]),
    Two([Value; 2]),
}

enum Task<'a> {
    Handler {
        handler: Handler<'a>,
        args: EvalArgs,
    },
}

enum Control<'a> {
    Return,
    Invoke(Task<'a>),
}

enum Frame {
    FoldRemainder,
    FoldStep,
}

struct Operation {
    first_fault: Option<Value>,
}

#[derive(Default)]
struct Engine<'a> {
    operations: Mutex<HashMap<std::thread::ThreadId, Operation>>,
    frames: Vec<Frame>,
    values: Vec<Value>,
    folds: Vec<reflection::Fold<'a>>,
}

impl<'code> Engine<'code> {
    fn push_value(&mut self, value: Value) {
        self.values.push(value);
    }
    fn push_frame(&mut self, frame: Frame) {
        self.frames.push(frame);
    }
    fn task(&mut self, task: Task<'code>) -> Control<'code> {
        Control::Invoke(task)
    }
}

include!("engine.rs");

fn fault(s: &str) -> Option<Value> {
    (s != "-").then(|| Value::Token(s.parse().unwrap()))
}

fn main() {
    let mut rows = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let [kind, input, seen, trace, answer, first] = fields[..] else {
            panic!("{line}")
        };
        let mut engine = Engine::default();
        let current = std::thread::current().id();
        engine.operations.lock().unwrap().insert(
            current,
            Operation {
                first_fault: fault(seen),
            },
        );
        let mut result = Value::Unit;
        let initial = Value::Token(7);
        let suffix = (kind == "prefix").then_some(Value::Token(2001));
        let mut control = match kind {
            "count" => engine.fold_items(
                reflection::FoldItems::Count(input.parse().unwrap()),
                initial,
                Handler("step"),
                &mut result,
            ),
            "values" | "prefix" => {
                let items = input
                    .strip_prefix('v')
                    .unwrap()
                    .bytes()
                    .map(|b| Value::Token((b - b'0').into()))
                    .collect();
                engine.type_fold(
                    reflection::TypeFold {
                        items,
                        remainder: suffix.clone(),
                    },
                    initial,
                    Handler("step"),
                    &mut result,
                )
            }
            _ => panic!("{line}"),
        };
        let mut actual = String::from("start");
        let mut remaining = trace.matches(',').count();
        loop {
            match control {
                Control::Return if engine.frames.is_empty() => break,
                Control::Return => (result, control) = engine.resume(result),
                Control::Invoke(Task::Handler { handler, args }) => {
                    assert_eq!(handler, Handler("step"));
                    remaining = remaining.checked_sub(1).expect("additional callback");
                    let (s, digit) = match args {
                        EvalArgs::One([Value::Token(s)]) if kind == "count" => (s, 4),
                        EvalArgs::Two([Value::Token(s), Value::Token(x)]) if kind != "count" => {
                            (s, x)
                        }
                        _ => panic!("wrong callback arguments: {line}"),
                    };
                    actual.push_str(&format!(",{s}.{digit}"));
                    if digit > 1 {
                        engine.record_operation_fault(&Value::Token(s + digit));
                    }
                    result = Value::Token((s * 5 + digit) % 1009);
                    control = Control::Return;
                }
            }
        }
        assert!(engine.folds.is_empty() && engine.values.is_empty());
        let mut expected = Value::Token(answer.parse().unwrap());
        if let Some(tail) = suffix {
            expected = value_pair(expected, tail);
        }
        assert_eq!(result, expected, "{line}");
        assert_eq!(actual, trace, "{line}");
        assert_eq!(
            engine.operations.lock().unwrap()[&current].first_fault,
            fault(first),
            "{line}"
        );
        rows += 1;
    }
    assert_eq!(rows, 21910);
}
