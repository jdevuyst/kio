//! Run the resolver's index with every ordering of the three declarations.
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead};

include!("index.rs");

fn key(i: usize) -> IdentityAliasKey {
    (format!("m{}", i % 2), format!("T{}", i / 2))
}

fn kinds(i: usize) -> Vec<Kind> {
    let unary = Kind::arrow_chain(1);
    if i % 2 == 0 {
        vec![Kind::Star, unary]
    } else {
        vec![unary, Kind::Star]
    }
}

fn node(i: usize) -> IdentityAliasNode {
    let binders = kinds(i);
    if i < 2 {
        IdentityAliasNode::Newtype { binders }
    } else {
        IdentityAliasNode::Alias {
            target: key((i - 2) / 2),
            binders,
        }
    }
}

fn main() {
    let mut count = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let words: Vec<_> = line.split_whitespace().collect();
        assert_eq!(words.len(), 6);
        let ids = [0, 1, 2].map(|i| words[i].parse::<usize>().unwrap());
        assert_eq!(ids, [count / 100, count / 10 % 10, count % 10]);
        let nodes = HashMap::from([0, 1, 2].map(|i| (key(i), node(ids[i]))));
        let index = IdentityAliasNewtypeIndex::from_nodes(nodes.clone());
        let expected = [0, 1, 2].map(|i| match words[i + 3] {
            "-" => None,
            "miss" => Some(None),
            label => {
                let slot = label.parse::<usize>().unwrap();
                assert!(ids[slot] < 2);
                Some(Some((key(slot), kinds(ids[slot]))))
            }
        });
        for (i, target) in expected.iter().enumerate() {
            let (owner, name) = key(i);
            assert_eq!(
                index.terminal_key(&owner, &name),
                target.as_ref().and_then(|r| r.as_ref()).map(|r| &r.0),
                "{line} at {i}"
            );
        }
        for [a, b] in [[0, 1], [0, 2], [1, 0], [1, 2], [2, 0], [2, 1]] {
            let mut memo = IdentityAliasResolutionMemo::new();
            for i in [a, b, 3 - a - b] {
                IdentityAliasNewtypeIndex::resolve_alias(&key(i), &nodes, &mut memo);
                assert_eq!(memo.get(&key(i)), expected[i].as_ref(), "{line} at {i}");
            }
            for (i, target) in expected.iter().enumerate() {
                assert_eq!(memo.get(&key(i)), target.as_ref(), "{line} after {a}, {b}");
            }
        }
        count += 1;
    }
    assert_eq!(count, 1000);
}
