//! Check the path transformation before and after the verified byte escapes.
use std::collections::BTreeMap;
use std::io::{self, BufRead};

include!("names.rs");

fn nominal(path: &str, leaf: &str) -> String {
    let name = QualifiedTypeName::new(path.split('/').map(str::to_owned).collect(), leaf).unwrap();
    exact_nominal_identity_frame(&name)
}

fn main() {
    let mut modules = BTreeMap::new();
    let mut cases = 0;
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split(' ').collect();
        let [
            source,
            value,
            ty,
            path,
            expected_key,
            module_frame,
            type_frame,
        ] = fields[..]
        else {
            panic!("{line}")
        };
        for (role, expected) in [(NameRole::Type, ty), (NameRole::Value, value)] {
            assert_eq!(
                validate_user_name(source, role).is_ok(),
                expected != "!",
                "{line}"
            );
            if expected != "!" {
                assert_eq!(host_name_core(source), expected, "{line}");
                assert_eq!(
                    encode_host_identity(source),
                    encode_source_identity(expected)
                );
            }
        }
        let valid = source
            .split('/')
            .all(|x| validate_user_name(x, NameRole::Module).is_ok());
        assert_eq!(valid, path != "!", "{line}");
        assert_eq!(valid, expected_key != "!", "{line}");
        assert_eq!(valid, module_frame != "!", "{line}");
        assert_eq!(ty != "!", type_frame != "!", "{line}");
        if ty != "!" {
            assert_eq!(nominal("a/b", source), type_frame, "{line}");
        }
        if valid {
            assert_eq!(nominal(source, "T_x"), module_frame, "{line}");
            let exact = encode_source_identity(path);
            assert_eq!(encode_host_identity(source), exact, "{line}");
            let key = host_module_key(source);
            assert_eq!(key, expected_key, "{line}");
            if source.contains('_') {
                assert_eq!(key, format!("KioModule_{exact}"));
            } else {
                assert_eq!(key, source.replace('/', "_"));
            }
            if let Some(other) = modules.insert(key, source.to_owned()) {
                assert_eq!(source, other);
            }
        }
        cases += 1;
    }
    assert_eq!(cases, 56041);
}
