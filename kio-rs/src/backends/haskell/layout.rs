//! Public Haskell module paths for resolved Kio owners.

use crate::backends::skin::windows_device_component;

/// Preferred source-module suffix shared by each public role's hierarchy.
///
/// `package` and the slash-separated `owner` are source identities, not the
/// configured Haskell namespace. The module plan resolves actual file-name
/// collisions after these lexical spellings are chosen.
pub(super) fn owner_suffix(package: &str, owner: &str) -> Vec<String> {
    let mut segments = owner.split('/');
    let root = segments.next().expect("a resolved module has a root");
    assert!(!root.is_empty(), "a resolved module has a nonempty root");
    if root != package {
        let mut result = vec!["Modules".to_owned(), module_segment(root)];
        result.extend(segments.map(module_segment));
        return result;
    }

    match segments.next() {
        None => vec!["Source".to_owned()],
        Some(first) => {
            let mut result = vec![module_segment(first)];
            result.extend(segments.map(module_segment));
            result
        }
    }
}

pub(super) fn module_segment(segment: &str) -> String {
    assert!(
        !segment.is_empty(),
        "a resolved module has nonempty path segments"
    );
    if segment.starts_with('_') {
        return format!("K'{segment}");
    }
    if windows_device_component(segment) {
        let mut escaped = format!("K'{segment}");
        escaped[2..3].make_ascii_uppercase();
        return escaped;
    }
    let mut result = segment.to_owned();
    result[0..1].make_ascii_uppercase();
    result
}

#[cfg(test)]
mod tests {
    use super::owner_suffix;

    #[test]
    fn preferred_owner_paths_preserve_source_components() {
        let cases: &[(&str, &[&str])] = &[
            ("store", &["Source"]),
            ("store/api", &["Api"]),
            ("store/api/word_nodes", &["Api", "Word_nodes"]),
            ("store/host", &["Host"]),
            ("store/source", &["Source"]),
            ("store/modules", &["Modules"]),
            ("store/interface", &["Interface"]),
            ("store/_api", &["K'_api"]),
            ("store/con", &["K'Con"]),
            ("store/com1", &["K'Com1"]),
            ("store/api_", &["Api_"]),
            ("other/api", &["Modules", "Other", "Api"]),
        ];
        for (owner, expected) in cases {
            let expected: Vec<_> = expected.iter().map(|part| (*part).to_owned()).collect();
            assert_eq!(owner_suffix("store", owner), expected, "{owner}");
        }
    }

    #[test]
    fn source_segments_remain_distinct_under_case_folding() {
        let owners = [
            "store/foobar",
            "store/foo_bar",
            "store/foo_bar_",
            "store/_foo_bar",
            "store/host",
            "store/k_host",
            "store/source",
            "store/modules",
            "store/modules/source",
            "modules/source",
            "store/foo/bar",
        ];
        let mut seen = std::collections::BTreeSet::new();
        for owner in owners {
            let folded = owner_suffix("store", owner).join(".").to_ascii_lowercase();
            assert!(seen.insert(folded), "unexpected collision for {owner}");
        }
    }
}

/// A type-owned module segment preserves source word boundaries so paths
/// remain distinct on case-insensitive filesystems.
pub(super) fn type_module_segment(source: &str) -> String {
    if source.starts_with('_') || windows_device_component(source) {
        format!("K'{source}")
    } else {
        source.to_owned()
    }
}

/// Source value spelling in an owner module or capability class.
pub(super) fn value_name(source: &str) -> String {
    if source.starts_with('_') {
        return format!("k'{source}");
    }
    let mut name = camel_words(source, false);
    if is_reserved_value(name.trim_end_matches('\'')) {
        name.push('\'');
    }
    name
}

/// Source type spelling. Reserved names belong to generated declarations in
/// the same owner host module.
pub(super) fn type_name(source: &str, reserved: &[&str]) -> String {
    if source.starts_with('_') {
        return format!("K'{source}");
    }
    let mut name = camel_words(source, true);
    if reserved.contains(&name.as_str()) {
        name = format!("K'{source}");
    }
    name
}

fn camel_words(source: &str, upper_first: bool) -> String {
    let stem = source.trim_end_matches('_');
    let suffix_len = source.len() - stem.len();
    let mut words = stem.split('_');
    let first = words.next().expect("a source name has a first word");
    assert!(!first.is_empty(), "a source name has a first word");
    let mut name = first.to_owned();
    if upper_first {
        name[0..1].make_ascii_uppercase();
    }
    for word in words {
        assert!(
            !word.is_empty(),
            "source words are separated by one underscore"
        );
        let mut word = word.to_owned();
        word[0..1].make_ascii_uppercase();
        name.push_str(&word);
    }
    name.extend(std::iter::repeat_n('\'', suffix_len));
    name
}

fn is_reserved_value(name: &str) -> bool {
    matches!(
        name,
        "by" | "case"
            | "class"
            | "data"
            | "default"
            | "deriving"
            | "do"
            | "else"
            | "forall"
            | "foreign"
            | "if"
            | "import"
            | "in"
            | "infix"
            | "infixl"
            | "infixr"
            | "instance"
            | "let"
            | "mdo"
            | "module"
            | "newtype"
            | "of"
            | "pattern"
            | "proc"
            | "rec"
            | "static"
            | "then"
            | "type"
            | "using"
            | "where"
    )
}

#[cfg(test)]
mod leaf_tests {
    use super::{type_name, value_name};

    #[test]
    fn leaf_names_preserve_affixes_and_reserved_words() {
        for (source, expected) in [
            ("foo_bar", "fooBar"),
            ("foo_bar_", "fooBar'"),
            ("foo_bar__", "fooBar''"),
            ("_foo", "k'_foo"),
            ("case", "case'"),
            ("by", "by'"),
            ("as", "as"),
            ("case_", "case''"),
            ("case__", "case'''"),
            ("data_", "data''"),
            ("a1_b2", "a1B2"),
        ] {
            assert_eq!(value_name(source), expected);
        }
        assert_eq!(type_name("Foo_bar__", &[]), "FooBar''");
        assert_eq!(type_name("_Foo", &[]), "K'_Foo");
        assert_eq!(type_name("Types", &["Types", "Host"]), "K'Types");
    }
}
pub(crate) fn default_cabal_package_name(package: &str) -> String {
    package.trim_matches('_').replace('_', "-")
}
