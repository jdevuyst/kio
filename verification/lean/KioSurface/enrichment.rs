//! Use distinct row numbers for the field, member and purity values.
use std::collections::BTreeMap;
use std::io::{self, BufRead};

include!("projection.rs");

#[derive(Default)]
struct PackageKeyInputs {
    pure_functions: BTreeMap<String, usize>,
    newtype_fields: BTreeMap<ScopedNewtypeName, usize>,
    newtype_members: BTreeMap<ScopedNewtypeName, usize>,
}

fn ids(rows: BTreeMap<ScopedNewtypeName, usize>) -> String {
    rows.values()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn main() {
    let paths = ["", "a", "a\0", "a\0a", "a/a", "aa", "b", "é"];
    let mut lines = io::stdin().lock().lines();
    for mask in 0..256 {
        let mut inputs = PackageKeyInputs::default();
        for (i, path) in paths.iter().enumerate() {
            if mask & (1 << i) != 0 {
                inputs.pure_functions.insert(path.to_string(), i);
            }
            let heads = [
                vec![],
                vec!["A".to_owned()],
                vec!["a".to_owned(), "A".to_owned()],
            ];
            for (j, head) in heads.into_iter().enumerate() {
                let row = 3 * i + j;
                let name = ScopedNewtypeName(path.to_string(), head);
                if mask & (1 << (row % 8)) != 0 {
                    inputs.newtype_fields.insert(name.clone(), row + 1);
                }
                if mask & (1 << ((row + 3) % 8)) != 0 {
                    inputs.newtype_members.insert(name, row + 1);
                }
            }
        }
        for (i, path) in paths.iter().enumerate() {
            let facts = inputs.scoped_to(path);
            let purity = facts.pure_functions.get(*path).copied().unwrap_or(8);
            assert_eq!(facts.pure_functions.len(), usize::from(purity != 8));
            for (name, row) in &facts.newtype_fields {
                assert_eq!(name.0, *path);
                assert_eq!(inputs.newtype_fields.get(name), Some(row));
            }
            for (name, row) in &facts.newtype_members {
                assert_eq!(name.0, *path);
                assert_eq!(inputs.newtype_members.get(name), Some(row));
            }
            let fields = ids(facts.newtype_fields);
            let members = ids(facts.newtype_members);
            assert_eq!(
                lines.next().unwrap().unwrap(),
                format!("{mask} {i} {purity} {fields} {members}")
            );
        }
    }
    assert!(lines.next().is_none());
}
