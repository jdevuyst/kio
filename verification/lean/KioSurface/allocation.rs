// IDs sort in reverse priority. The module beats the source name,
// which in turn beats the synthetic name. The allocator must sort.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead};

include!("allocator.rs");

const IDS: [&str; 3] = ["z", "b", "a"];

fn main() {
    let mut observed = BTreeSet::new();
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace();
        let input: [usize; 8] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        let [a, b, c, limit, reserved, forbidden, shared, seed] = input;
        assert!(a < 3 && b < 3 && c < 3 && [0, 1, 4].contains(&limit));
        assert!(reserved < 2 && forbidden < 2 && shared < 8 && seed < 2);
        assert!(observed.insert(input), "duplicate {line}");
        let active = BTreeMap::from(std::array::from_fn::<_, 3, _>(|i| {
            let claim = PublicNameClaim {
                id: IDS[i].into(),
                scope: String::new(),
                preferred: format!("K{}", [a, b, c][i]),
                is_module: i == 0,
                is_source: i == 1,
                forbidden_keys: if forbidden == 1 && i == 1 {
                    BTreeSet::from(["k1".into()])
                } else {
                    BTreeSet::new()
                },
            };
            (claim.id.clone(), claim)
        }));
        let mut assigned = BTreeMap::from([("retired".to_owned(), "K2".to_owned())]);
        if seed == 1 {
            assigned.insert(IDS[1].into(), "K1".into());
        }
        let mut reserved_keys = BTreeSet::new();
        if reserved == 1 {
            reserved_keys.insert("k0".into());
        }
        let exhausted = allocate_public_name_epoch_overlapping(
            &active,
            &mut assigned,
            &reserved_keys,
            &str::to_ascii_lowercase,
            |_, i| (i < limit).then(|| format!("k{i}")),
            &|x, y| {
                if x.id == y.id {
                    return true;
                }
                let omitted = IDS.iter().position(|&id| x.id != id && y.id != id).unwrap();
                shared & (4 >> omitted) != 0
            },
        );
        assert!(!assigned.contains_key("retired"), "{line}");
        for id in IDS {
            let expected = fields.next().unwrap();
            let actual = assigned.get(id).map(String::as_str).unwrap_or("-");
            assert_eq!(actual, expected, "{line}");
        }
        assert_eq!(fields.next(), Some("|"));
        let expected: Vec<_> = fields.map(|i| IDS[i.parse::<usize>().unwrap()]).collect();
        assert_eq!(exhausted, expected, "{line}");
    }
    assert_eq!(observed.len(), 5184);
}
