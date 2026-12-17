// AliasViewId denotes the entire captured argument, including its context.
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader};

include!("materializer.rs");

struct Arena {
    arena_active: bool,
    arg_ropes: Vec<AliasArgRopeNode>,
}

impl Arena {
    fn parse(&mut self, input: &mut &str) -> AliasArgRopeId {
        if let Some(rest) = input.strip_prefix('+') {
            *input = rest;
            let left = self.parse(input);
            let right = self.parse(input);
            self.concat_args(left, right)
        } else {
            let (values, rest) = input.strip_prefix('[').unwrap().split_once(']').unwrap();
            *input = rest;
            self.arg_leaf(if values.is_empty() {
                vec![]
            } else {
                values.split(',').map(view).collect()
            })
        }
    }
}

fn view(s: &str) -> AliasViewId {
    AliasViewId(s.parse().unwrap())
}

pub(super) fn check(path: std::ffi::OsString) {
    let reader = BufReader::new(std::fs::File::open(path).unwrap());
    let mut seen = BTreeSet::new();
    let mut splits = 0;
    for line in reader.lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace();
        let mut input = fields.next().unwrap();
        assert!(
            seen.insert(input.to_owned()),
            "duplicate argument tree {input}"
        );
        let expected: Vec<_> = fields.map(view).collect();
        let mut arena = Arena {
            arena_active: false,
            arg_ropes: Vec::new(),
        };
        let root = arena.parse(&mut input);
        assert_eq!(input, "");
        assert_eq!(arena.arg_rope_len(root), expected.len(), "{line}");
        for n in 0..=expected.len() {
            let (first, rest) = arena.split_arg_prefix(root, n);
            assert_eq!(first, expected[..n], "{line} at {n}");
            assert_eq!(
                arena.arg_rope_len(rest),
                expected.len() - n,
                "{line} at {n}"
            );
            assert_eq!(
                arena.collect_arg_views(rest),
                expected[n..],
                "{line} at {n}"
            );
            assert_eq!(arena.collect_arg_views(root), expected, "{line} at {n}");
            splits += 1;
        }
    }
    assert_eq!(seen.len(), 441);
    println!(
        "Checked {splits} argument splits against {} Lean trees.",
        seen.len()
    );
}
