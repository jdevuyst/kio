//! Supply leaves and an observable comparison to the production grouping
//! loop and final argument iterator extracted by the comparison driver.
use std::io::{self, BufRead};
use std::rc::Rc;

type EvalRef<T> = Rc<T>;

#[derive(Clone, Debug)]
enum Value {
    Atom(usize),
    Data(EvalRef<DataValue>),
}

#[derive(Debug)]
enum DataConstructorIdentity {
    Core(String),
}

#[derive(Debug)]
struct DataValue {
    identity: DataConstructorIdentity,
    args: Vec<Value>,
}

impl DataValue {
    fn args(&self) -> &[Value] {
        &self.args
    }
}

struct EvalCtx<'a>(&'a usize);

fn nf_eq_checked(x: &Value, y: &Value, ctx: &EvalCtx<'_>) -> Result<bool, Value> {
    let (Value::Atom(a), Value::Atom(b)) = (x, y) else {
        unreachable!()
    };
    if 3 * a + b == *ctx.0 {
        Err(Value::Atom(*ctx.0))
    } else {
        Ok(a == b)
    }
}

include!("production.rs");

fn groups(text: &str, fault: usize) -> String {
    let data: Vec<_> = text
        .bytes()
        .map(|x| Value::Atom((x - b'0').into()))
        .collect();
    match group_by_nf_eq_checked(&data, &EvalCtx(&fault)) {
        Err(Value::Atom(n)) => format!("!{n}"),
        Err(_) => unreachable!(),
        Ok(gs) => gs
            .iter()
            .map(|g| g.iter().map(usize::to_string).collect::<String>())
            .collect::<Vec<_>>()
            .join(","),
    }
}

fn parse(input: &mut std::str::Chars<'_>) -> Value {
    let c = input.next().unwrap();
    let name = match c {
        'p' => "__pair__",
        'a' => "application",
        's' => "sequence",
        't' => "type",
        _ => return Value::Atom(c.to_digit(10).unwrap() as usize),
    };
    Value::Data(Rc::new(DataValue {
        identity: DataConstructorIdentity::Core(name.into()),
        args: vec![parse(input), parse(input)],
    }))
}

fn render(v: &Value) -> String {
    match v {
        Value::Atom(n) => n.to_string(),
        Value::Data(d) => {
            let DataConstructorIdentity::Core(name) = &d.identity;
            let head = if name == "__pair__" {
                'p'
            } else {
                name.chars().next().unwrap()
            };
            format!("{head}{}{}", render(&d.args[0]), render(&d.args[1]))
        }
    }
}

fn read(text: &str) -> String {
    let mut chars = text.chars();
    let mut values = vec![];
    while !chars.as_str().is_empty() {
        values.push(parse(&mut chars));
    }
    let mut args = Args::new(Rc::new(values));
    let mut answer = String::new();
    while let Some(next) = args.next() {
        answer.push_str(&render(&next));
        assert!(answer.len() <= text.len(), "cursor did not advance");
    }
    assert!(args.next().is_none());
    answer
}

fn main() {
    let mut counts = [0, 0];
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        match line.split(':').collect::<Vec<_>>().as_slice() {
            ["g", input, fault, expected] => {
                assert_eq!(groups(input, fault.parse().unwrap()), *expected, "{line}");
                counts[0] += 1;
            }
            ["p", input, expected] => {
                assert_eq!(read(input), *expected, "{line}");
                counts[1] += 1;
            }
            _ => panic!("{line}"),
        }
    }
    assert_eq!(counts, [10_930, 585]);
}
