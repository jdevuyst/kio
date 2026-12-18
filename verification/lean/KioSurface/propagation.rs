use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead};

struct Context {
    effects: HashMap<String, Effect>,
}

include!("closure.rs");

fn has(mask: u64, i: usize) -> bool {
    mask & (1 << i) != 0
}

fn check(n: usize, graph: u64, facts: &[(u64, u64)]) {
    let name = |i: usize| format!("fn{i}");
    let calls: BTreeMap<_, BTreeSet<_>> = (0..n)
        .map(|i| {
            (
                name(i),
                (0..n).filter(|j| has(graph, n * i + j)).map(name).collect(),
            )
        })
        .collect();
    for &(seed, answer) in facts {
        let mut ctx = Context {
            effects: HashMap::new(),
        };
        ctx.fill(
            (0..n).map(|i| (name(i), has(seed, i))).collect(),
            calls.clone().into_iter().collect(),
        );
        assert_eq!(ctx.effects.len(), n);
        for i in 0..n {
            assert_eq!(
                ctx.effects[&name(i)] == Effect::Effectful,
                has(answer, i),
                "effect at {i}, graph {graph}, seed {seed}"
            );
        }
    }

    // One distinct constraint per seed, propagated together in a single table.
    let constraints = |initial: bool| {
        (0..n)
            .map(|i| {
                let labels = facts
                    .iter()
                    .filter(|&&(seed, answer)| has(if initial { seed } else { answer }, i))
                    .map(|(seed, _)| format!("c{seed}"))
                    .collect::<BTreeSet<_>>();
                (name(i), labels)
            })
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        propagate_exact_constraints(&constraints(true), &calls),
        constraints(false),
        "constraint graph {graph}"
    );
}

fn main() {
    let mut graphs = BTreeMap::<_, Vec<_>>::new();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split_ascii_whitespace();
        let n = fields.next().unwrap().parse::<usize>().unwrap();
        let edges = fields.next().unwrap().parse::<u64>().unwrap();
        let seed = fields.next().unwrap().parse::<u64>().unwrap();
        let answer = fields.next().unwrap().parse::<u64>().unwrap();
        assert!(fields.next().is_none());
        graphs.entry((n, edges)).or_default().push((seed, answer));
    }
    for edges in 0..512 {
        let seeds: Vec<_> = graphs[&(3, edges)].iter().map(|r| r.0).collect();
        assert!(seeds.into_iter().eq(0..8));
    }
    for ((n, edges), facts) in graphs {
        check(n, edges, &facts);
    }
}
