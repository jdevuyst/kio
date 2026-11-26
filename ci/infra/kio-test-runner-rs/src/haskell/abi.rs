//! Independent public Haskell module, declaration and Cabal name spellings.

pub(crate) fn public_module_segment(source: &str) -> String {
    let device = matches!(source, "con" | "prn" | "aux" | "nul")
        || (source.len() == 4
            && (source.starts_with("com") || source.starts_with("lpt"))
            && matches!(source.as_bytes()[3], b'1'..=b'9'));
    if source.starts_with('_') {
        return format!("K'{source}");
    }
    let mut part = source.to_owned();
    part[0..1].make_ascii_uppercase();
    if device { format!("K'{part}") } else { part }
}

/// The public module containing declarations owned by `owner`.  This is
/// derived from the source package identity, not from its target namespace.
pub(crate) fn public_owner_module(namespace: &str, package: &str, owner: &str) -> String {
    let mut path = owner.split('/');
    let root = path.next().expect("module owner has a root");
    let mut parts = Vec::new();
    if root == package {
        if let Some(first) = path.next() {
            let mut first = public_module_segment(first);
            if [
                "Source",
                "Modules",
                "Host",
                "Types",
                "Internal",
                "Interface",
            ]
            .contains(&first.as_str())
            {
                first.insert_str(0, "K'");
            }
            parts.push(first);
        } else {
            parts.push("Source".to_owned());
        }
    } else {
        parts.extend(["Modules".to_owned(), public_module_segment(root)]);
    }
    parts.extend(path.map(public_module_segment));
    format!("{namespace}.{}", parts.join("."))
}

/// Type-owned member module spelling keeps source word boundaries.
pub(crate) fn public_type_module_segment(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let device = matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || (lower.len() == 4
            && (lower.starts_with("com") || lower.starts_with("lpt"))
            && matches!(lower.as_bytes()[3], b'1'..=b'9'));
    if source.starts_with('_') || device {
        format!("K'{source}")
    } else {
        source.to_owned()
    }
}

/// Public value spelling for a source identifier in an owner module.
pub(crate) fn public_value_name(source: &str) -> String {
    if source.starts_with('_') {
        return format!("k'{source}");
    }
    let stem = source.trim_end_matches('_');
    let mut words = stem.split('_');
    let mut name = words
        .next()
        .expect("source name has a first word")
        .to_owned();
    for word in words {
        let mut word = word.to_owned();
        word[0..1].make_ascii_uppercase();
        name.push_str(&word);
    }
    name.extend(std::iter::repeat_n('\'', source.len() - stem.len()));
    if matches!(
        name.as_str(),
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
    ) {
        format!("k'{source}")
    } else {
        name
    }
}

/// Associated type leaf in an owner capability class.
pub(crate) fn public_type_name(source: &str) -> String {
    if source.starts_with('_') {
        return format!("K'{source}");
    }
    let stem = source.trim_end_matches('_');
    let mut name = String::new();
    for word in stem.split('_') {
        let mut word = word.to_owned();
        word[0..1].make_ascii_uppercase();
        name.push_str(&word);
    }
    name.extend(std::iter::repeat_n('\'', source.len() - stem.len()));
    if name == "Types" || name == "Host" {
        format!("K'{source}")
    } else {
        name
    }
}

/// Cabal package identity for an already validated target namespace.
pub(crate) fn cabal_package_name(namespace: &str) -> String {
    let mut words = Vec::new();
    let mut chars = namespace.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '.' => words.push("dot".to_owned()),
            '_' => words.push("under".to_owned()),
            '\'' => words.push("prime".to_owned()),
            'A'..='Z' => {
                let mut word = ch.to_ascii_lowercase().to_string();
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                {
                    word.push(chars.next().unwrap());
                }
                if word.starts_with('x')
                    || matches!(word.as_str(), "dot" | "under" | "prime")
                    || word.starts_with("lower")
                {
                    word.insert(0, 'x');
                }
                words.push(word);
            }
            'a'..='z' | '0'..='9' => {
                let mut word = format!("lower{ch}");
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                {
                    word.push(chars.next().unwrap());
                }
                words.push(word);
            }
            _ => unreachable!("validated Haskell namespace"),
        }
    }
    format!("kio-{}", words.join("-"))
}

#[cfg(test)]
mod public_name_tests {
    use super::{cabal_package_name, public_owner_module, public_value_name};

    #[test]
    fn cabal_names_preserve_namespace_punctuation_and_case() {
        assert_eq!(cabal_package_name("Greeter"), "kio-greeter");
        assert_eq!(cabal_package_name("Foo.Bar"), "kio-foo-dot-bar");
        let inputs = [
            "FooBar", "Foo.Bar", "Foo_Dot", "Foo_bar", "Foo_Bar", "Foo'Bar", "Xdot", "Dot",
            "Lowerbar",
        ];
        let distinct: std::collections::BTreeSet<_> =
            inputs.iter().map(|x| cabal_package_name(x)).collect();
        assert_eq!(distinct.len(), inputs.len());
    }

    #[test]
    fn public_names_follow_source_owner_and_affixes() {
        for (owner, expected) in [
            ("store", "Vendor.Shop.Source"),
            ("store/api/word_nodes", "Vendor.Shop.Api.Word_nodes"),
            ("store/interface", "Vendor.Shop.K'Interface"),
            ("store/con", "Vendor.Shop.K'Con"),
            ("other/api", "Vendor.Shop.Modules.Other.Api"),
        ] {
            assert_eq!(public_owner_module("Vendor.Shop", "store", owner), expected);
        }
        for (source, expected) in [
            ("foo_bar", "fooBar"),
            ("foo_bar_", "fooBar'"),
            ("foo_bar__", "fooBar''"),
            ("_foo", "k'_foo"),
            ("case", "k'case"),
        ] {
            assert_eq!(public_value_name(source), expected);
        }
    }
}
