// IDs sort in reverse priority. The module beats the source name,
// which in turn beats the synthetic name. The allocator must sort.
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufRead};

include!("allocator.rs");

const IDS: [&str; 3] = ["z", "b", "a"];

// Replay every owner of the scope together. No family shortcuts, even
// for preferred keys that never collide. Retire b, then reintroduce it.
fn fallback(claim: &PublicNameClaim, i: usize) -> Option<String> {
    (i < 6).then(|| format!("{}{}", claim.preferred, "_".repeat(i + 1)))
}

fn history(leaves: [&str; 3], mask: usize) -> bool {
    let [module, source, helper] = std::array::from_fn(|i| PublicNameClaim {
        id: IDS[i].into(),
        scope: "api".into(),
        preferred: leaves[i].to_owned(),
        is_module: i == 0,
        is_source: i == 1,
        forbidden_keys: BTreeSet::new(),
    });
    let mut changed = helper.clone();
    if mask & 1 != 0 {
        changed.forbidden_keys.insert("k".into());
    }
    // The helper's owner survives a change to its source parameter name.
    // Include both a move across families and a change within one family.
    if mask & 8 != 0 {
        changed.preferred = "M".into();
    }
    // A named slot can become anonymous or vice versa. This affects the
    // priority of a new assignment, not whether the declarations overlap.
    if mask & 16 != 0 {
        changed.is_source = true;
    }
    let mut reserved = BTreeSet::new();
    if mask & 2 != 0 {
        reserved.insert("k_".to_owned());
    }
    let overlaps = |x: &PublicNameClaim, y: &PublicNameClaim| {
        mask & 4 == 0 || x.id == y.id || x.id == IDS[1] || y.id == IDS[1]
    };
    let deltas = [
        PublicNameDelta {
            generation: 1,
            added: vec![helper.clone(), source.clone()],
            removed: vec![],
        },
        PublicNameDelta {
            generation: 2,
            added: vec![module.clone(), changed.clone()],
            removed: vec![],
        },
        PublicNameDelta {
            generation: 3,
            added: vec![],
            removed: vec![source.id.clone()],
        },
    ];
    let current = [source, module, helper];
    let mut expected = BTreeMap::new();
    let mut active = BTreeMap::new();
    let key = str::to_ascii_lowercase;
    for delta in &deltas {
        for id in &delta.removed {
            active.remove(id);
            expected.remove(id);
        }
        for c in &delta.added {
            active.insert(c.id.clone(), c.clone());
        }
        assert!(
            allocate_public_name_epoch_overlapping(
                &active,
                &mut expected,
                &reserved,
                &key,
                fallback,
                &overlaps
            )
            .is_empty()
        );
    }
    let active = BTreeMap::from(current.clone().map(|c| (c.id.clone(), c)));
    assert!(
        allocate_public_name_epoch_overlapping(
            &active,
            &mut expected,
            &reserved,
            &key,
            fallback,
            &overlaps
        )
        .is_empty()
    );
    let groups = BTreeMap::from([("api".to_owned(), reserved)]);
    let run = |family: fn(&str) -> String| {
        allocate_public_names_by_claim(&current, &deltas, &groups, family, key, fallback, overlaps)
            .unwrap()
    };
    let actual = run(|s| s.trim_end_matches('_').to_ascii_lowercase());
    assert_eq!(actual, expected, "{leaves:?}, {mask}");
    for x in &current {
        for y in &current {
            if x.id != y.id && overlaps(x, y) {
                assert_ne!(key(&actual[&x.id]), key(&actual[&y.id]));
            }
        }
    }
    // Keep the broken partition as a control. It separates K from K_
    // even when K has to fall back to K_.
    run(key) != expected
}

fn histories() {
    const LEAVES: [&str; 5] = ["K", "k", "K_", "M", "m_"];
    let mut broken = 0;
    for a in LEAVES {
        for b in LEAVES {
            for c in LEAVES {
                for mask in 0..32 {
                    broken += usize::from(history([a, b, c], mask));
                }
            }
        }
    }
    assert!(broken > 0, "insensitive to separating fallback collisions");
}

fn main() {
    histories();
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
