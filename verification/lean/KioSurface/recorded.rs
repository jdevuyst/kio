// Match each sealed prefix and the provisional generation. The source,
// module and helper have different priorities from their lexical order.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead};

include!("allocator.rs");

const IDS: [&str; 3] = ["z", "b", "a"];

fn main() {
    let mut observed = BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace();
        let input: [usize; 5] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        let [a, b, c, mask, count] = input;
        assert!(a < 3 && b < 3 && c < 3 && mask < 16 && (1..=4).contains(&count));
        assert!(observed.insert(input), "duplicate {line}");
        let [module, source, helper] = std::array::from_fn(|i| PublicNameClaim {
            id: IDS[i].into(),
            scope: "api".into(),
            preferred: format!("k{}", "_".repeat([a, b, c][i])),
            is_module: i == 0,
            is_source: i == 1,
            forbidden_keys: BTreeSet::new(),
        });
        let mut changed = helper.clone();
        if mask & 2 != 0 {
            changed.forbidden_keys.insert(changed.preferred.clone());
        }
        let generations = [
            vec![helper.clone()],
            vec![changed, module.clone()],
            vec![helper.clone(), source.clone()],
            vec![helper, source, module],
        ];
        let mut recorder = PublicNameHistory::default();
        for (i, active) in generations.iter().take(count.min(3)).enumerate() {
            let mut renewed = BTreeSet::new();
            if i == 1 && mask & 4 != 0 {
                renewed.insert(IDS[2].to_owned());
            }
            recorder.record(
                (i + 1) as u32,
                active.iter().map(|r| (r.id.clone(), r.clone())).collect(),
                &renewed,
            );
        }
        let mut reserved = BTreeMap::new();
        if mask & 1 != 0 {
            reserved.insert("api".to_owned(), BTreeSet::from(["k_".to_owned()]));
        }
        let actual = allocate_public_names_by_claim(
            &generations[count - 1],
            &recorder.finish(),
            &reserved,
            |s| s.trim_end_matches('_').to_owned(),
            str::to_owned,
            |r, i| (i < 6).then(|| format!("{}{}", r.preferred, "_".repeat(i + 1))),
            |x, y| mask & 8 == 0 || x.id == y.id || x.is_source || y.is_source,
        )
        .unwrap();
        assert_eq!(actual.len(), generations[count - 1].len(), "{line}");
        for id in IDS {
            let expected = fields.next().unwrap();
            let name =
                (expected != "-").then(|| format!("k{}", "_".repeat(expected.parse().unwrap())));
            assert_eq!(actual.get(id), name.as_ref(), "{line}, owner {id}");
        }
        assert!(fields.next().is_none(), "{line}");
    }
    assert_eq!(observed.len(), 1728);
}
