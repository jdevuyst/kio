//! One optional byte budget per runner cache partition.
use std::env;

pub fn cache_size_from_env() -> Result<Option<u64>, String> {
    match env::var("KIO_TEST_RUNNER_BUILD_CACHE_SIZE") {
        Ok(value) if value.is_empty() => Ok(None),
        Ok(value) => parse_cache_size_literal(&value).map(Some),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err("KIO_TEST_RUNNER_BUILD_CACHE_SIZE must be valid Unicode".to_owned())
        }
    }
}

/// Parse a byte count with an optional binary `K`/`M`/`G`/`T` (or
/// `KB`/`MB`/…) suffix into bytes. Rejects zero and overflow.
pub fn parse_cache_size_literal(value: &str) -> Result<u64, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("KIO_TEST_RUNNER_BUILD_CACHE_SIZE must not be blank".to_owned());
    }
    let upper = trimmed.to_ascii_uppercase();
    let (digits, multiplier) = match upper.as_str() {
        s if s.ends_with("KB") => (&trimmed[..trimmed.len() - 2], 1024_u64),
        s if s.ends_with('K') => (&trimmed[..trimmed.len() - 1], 1024_u64),
        s if s.ends_with("MB") => (&trimmed[..trimmed.len() - 2], 1024_u64.pow(2)),
        s if s.ends_with('M') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(2)),
        s if s.ends_with("GB") => (&trimmed[..trimmed.len() - 2], 1024_u64.pow(3)),
        s if s.ends_with('G') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(3)),
        s if s.ends_with("TB") => (&trimmed[..trimmed.len() - 2], 1024_u64.pow(4)),
        s if s.ends_with('T') => (&trimmed[..trimmed.len() - 1], 1024_u64.pow(4)),
        _ => (trimmed, 1_u64),
    };
    let base = digits.trim().parse::<u64>().map_err(|_| {
        format!(
            "KIO_TEST_RUNNER_BUILD_CACHE_SIZE must be a byte count with optional K/M/G/T suffix; got {value:?}"
        )
    })?;
    if base == 0 {
        return Err("KIO_TEST_RUNNER_BUILD_CACHE_SIZE must be greater than zero".to_owned());
    }
    base.checked_mul(multiplier)
        .ok_or_else(|| format!("KIO_TEST_RUNNER_BUILD_CACHE_SIZE is too large: {value:?}"))
}
