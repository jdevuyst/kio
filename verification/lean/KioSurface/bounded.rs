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

fn final_ordinal() {
    let n = usize::MAX;
    let room = 2 + n.to_string().len();
    for sep in ['_', '\''] {
        let expected = format!("A{sep}{n}");
        assert_eq!(
            backends::skin::bounded_stem_ordinal("A", room, sep, n),
            Some(expected)
        );
        assert_eq!(
            backends::skin::bounded_stem_ordinal("A", room - 1, sep, n),
            None
        );
    }
    let expected = Some(format!("A_{n}"));
    assert_eq!(java::class_name_fallback("A", n - 1, room), expected);
    assert_eq!(java_owner_fallback("A", n - 1, room), expected);
}

fn main() {
    final_ordinal();
    let mut n = 0;
    let mut by_word = [0usize; 2];
    let stem = "A".repeat(256);
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let parts: Vec<_> = line.split(' ').collect();
        if let ["compact", bits, width, index, expected] = parts[..] {
            let bits = bits.parse::<u32>().unwrap();
            if bits <= usize::BITS {
                let limit = width.parse().unwrap();
                let index = index.parse().unwrap();
                let name = java::class_name_fallback(&stem, index, limit);
                assert_eq!(name.as_deref().unwrap_or("!"), expected, "{line}");
                by_word[usize::from(bits == 64)] += 1;
            }
            continue;
        }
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
    assert_eq!(by_word[0], 227);
    if usize::BITS == 64 {
        assert_eq!(by_word[1], 692);
    }
    println!("Compact names by 32-bit and 64-bit index range: {by_word:?}");
    for width in 0..=3 {
        compact(width);
    }
}
