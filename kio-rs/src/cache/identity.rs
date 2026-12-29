pub const IMPLEMENTATION_TAG: &str = "kio-rs";
pub const COMPILER_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const FEATURE_SET: &str = env!("KIO_FEATURE_SET");
pub const COMPILER_CACHE_ID: &str = env!("KIO_COMPILER_CACHE_ID");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_cache_id_is_blake3_hex() {
        assert_eq!(COMPILER_CACHE_ID.len(), 64);
        assert!(COMPILER_CACHE_ID.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn feature_set_names_every_declared_crate_feature() {
        let manifest = include_str!("../../Cargo.toml")
            .parse::<toml::Table>()
            .unwrap();
        let mut declared: Vec<_> = manifest["features"]
            .as_table()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|name| *name != "default")
            .collect();
        declared.sort_unstable();
        let recorded: Vec<_> = FEATURE_SET
            .split(';')
            .map(|entry| entry.split_once('=').unwrap().0)
            .collect();
        assert_eq!(recorded, declared);
    }

    #[test]
    fn hyphenated_feature_records_its_build_state() {
        let expected = format!("repl-core={}", cfg!(feature = "repl-core"));
        assert!(
            FEATURE_SET.split(';').any(|entry| entry == expected),
            "{FEATURE_SET}"
        );
    }
}
