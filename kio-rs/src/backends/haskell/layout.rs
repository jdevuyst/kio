//! Public Haskell module paths for resolved Kio owners.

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
    if is_windows_device_name(segment) {
        let mut escaped = format!("K'{segment}");
        escaped[2..3].make_ascii_uppercase();
        return escaped;
    }
    let mut result = segment.to_owned();
    result[0..1].make_ascii_uppercase();
    result
}

fn is_windows_device_name(segment: &str) -> bool {
    matches!(segment, "con" | "prn" | "aux" | "nul")
        || (segment.len() == 4
            && (segment.starts_with("com") || segment.starts_with("lpt"))
            && matches!(segment.as_bytes()[3], b'1'..=b'9'))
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
    if source.starts_with('_') || is_windows_device_name(&source.to_ascii_lowercase()) {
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
    if is_reserved_value(&name) {
        name = format!("k'{source}");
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
            ("case", "k'case"),
            ("by", "k'by"),
            ("as", "as"),
            ("case_", "case'"),
            ("a1_b2", "a1B2"),
        ] {
            assert_eq!(value_name(source), expected);
        }
        assert_eq!(type_name("Foo_bar__", &[]), "FooBar''");
        assert_eq!(type_name("_Foo", &[]), "K'_Foo");
        assert_eq!(type_name("Types", &["Types", "Host"]), "K'Types");
    }
}
/// Cabal distribution identity derived from the exact Haskell namespace.
pub(super) fn cabal_package_name(namespace: &str) -> String {
    let bytes = namespace.as_bytes();
    let mut parts = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let ch = bytes[index];
        match ch {
            b'.' => {
                parts.push("dot".to_owned());
                index += 1;
            }
            b'_' => {
                parts.push("under".to_owned());
                index += 1;
            }
            b'\'' => {
                parts.push("prime".to_owned());
                index += 1;
            }
            b'A'..=b'Z' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && (bytes[index].is_ascii_lowercase() || bytes[index].is_ascii_digit())
                {
                    index += 1;
                }
                let mut word = namespace[start..index].to_ascii_lowercase();
                if word.starts_with('x')
                    || matches!(word.as_str(), "dot" | "under" | "prime")
                    || word.starts_with("lower")
                {
                    word.insert(0, 'x');
                }
                parts.push(word);
            }
            b'a'..=b'z' | b'0'..=b'9' => {
                let start = index;
                while index < bytes.len()
                    && (bytes[index].is_ascii_lowercase() || bytes[index].is_ascii_digit())
                {
                    index += 1;
                }
                parts.push(format!("lower{}", &namespace[start..index]));
            }
            _ => {
                unreachable!("a validated Haskell namespace contains only ASCII module characters")
            }
        }
    }
    format!("kio-{}", parts.join("-"))
}

#[cfg(test)]
mod cabal_name_tests {
    use super::cabal_package_name;
    #[test]
    fn namespace_casing_and_punctuation_remain_distinct() {
        let names = [
            "Greeter", "FooBar", "Foo.Bar", "Foo_Dot", "Foo_bar", "Foo_Bar", "Foo'Bar", "Xdot",
            "Dot", "Lowerbar",
        ];
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let package = cabal_package_name(name);
            assert!(seen.insert(package), "collision for {name}");
        }
        assert_eq!(cabal_package_name("Greeter"), "kio-greeter");
        assert_eq!(cabal_package_name("Foo.Bar"), "kio-foo-dot-bar");
    }
}
