//! Compare readable suffixes and check the compact Java enumeration separately.
use std::collections::BTreeSet;
use std::io::{self, BufRead};

include!("leaves.rs");

fn compact(limit: usize) {
    let mut expected = BTreeSet::new();
    let mut layer = vec![String::new()];
    for width in 1..=limit {
        let alphabet = if width == 1 {
            "abcdefghijklmnopqrstuvwxyz_$"
        } else {
            "abcdefghijklmnopqrstuvwxyz0123456789_$"
        };
        layer = layer
            .iter()
            .flat_map(|stem| alphabet.chars().map(move |c| format!("{stem}{c}")))
            .collect();
        expected.extend(layer.iter().cloned());
    }
    let mut actual = BTreeSet::new();
    for i in 0..=expected.len() + 9 {
        let Some(name) = java::class_name_fallback("LongWord", i, limit) else {
            assert_eq!(actual, expected);
            return;
        };
        actual.insert(name.to_ascii_lowercase());
    }
    panic!("Java enumeration failed to terminate at width {limit}");
}

fn main() {
    let mut n = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<_> = line.split(' ').collect();
        let [leaf, separator, width, ordinal, expected, normalized] = parts[..] else {
            panic!("{line}")
        };
        let limit = width.parse().unwrap();
        let count: usize = ordinal.parse().unwrap();
        let name =
            backends::skin::bounded_stem_ordinal(leaf, limit, separator.parse().unwrap(), count);
        assert_eq!(name.as_deref().unwrap_or("!"), expected, "{line}");
        if let Some(name) = name {
            assert_eq!(name.to_ascii_lowercase(), normalized, "{line}");
            if separator == "_" {
                assert_eq!(
                    java::class_name_fallback(leaf, count - 1, limit),
                    Some(name)
                );
            } else {
                let budget =
                    backends::skin::NATIVE_ASCII_COMPONENT_MAX - module_filename_overhead();
                assert_eq!(module_leaf_fits(&name), name.len() <= budget, "{line}");
            }
        }
        n += 1;
    }
    assert_eq!(n, 5016);
    for width in 0..=3 {
        compact(width);
    }
}
