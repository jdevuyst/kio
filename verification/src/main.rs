//! Standalone proof checks. Read production inputs from the checkout selected
//! by the caller, including when the checker itself is reused from a cache.
mod compilers;
#[path = "../lean/driver.rs"]
mod lean;
#[path = "../verus/driver.rs"]
mod verus;

use std::{env, fs, path::Path, process::ExitCode};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

fn read(path: impl AsRef<Path>) -> Result<String> {
    let path = path.as_ref();
    fs::read_to_string(path)
        .map(|s| s.replace("\r\n", "\n"))
        .map_err(|e| format!("reading {}: {e}", path.display()).into())
}

// A changed or ambiguous production site needs review before a projection or
// mutation can be trusted. Check the count even for identity substitutions.
fn split<'a>(text: &'a str, marker: &str) -> Result<(&'a str, &'a str)> {
    match text.split_once(marker) {
        Some((left, right)) if !marker.is_empty() && !right.contains(marker) => Ok((left, right)),
        _ => Err(format!("expected exactly one occurrence of {marker:?}").into()),
    }
}

fn once(text: &str, marker: &str, replacement: &str) -> Result<String> {
    let (left, right) = split(text, marker)?;
    Ok(format!("{left}{replacement}{right}"))
}

/// Match a complete source construct exactly once. A second match means
/// that the projection has lost its intended boundary.
fn unique<'a>(text: &'a str, pattern: &str) -> Result<fancy_regex::Captures<'a, str>> {
    unique_match(text, &fancy_regex::Regex::new(pattern)?)
}

fn unique_match<'a>(
    text: &'a str,
    regex: &fancy_regex::Regex,
) -> Result<fancy_regex::Captures<'a, str>> {
    let pattern = regex.as_str();
    let mut matches = regex.captures_iter(text);
    let captures = matches
        .next()
        .transpose()?
        .ok_or_else(|| format!("missing source pattern {pattern:?}"))?;
    if matches.next().transpose()?.is_some() {
        return Err(format!("ambiguous source pattern {pattern:?}").into());
    }
    Ok(captures)
}

/// Read a single delimited block, allowing the closing delimiter to recur in
/// the rest of the file.
fn between<'a>(source: &'a str, start: &str, end: &str) -> Result<&'a str> {
    split(source, start)?
        .1
        .split_once(end)
        .map(|(part, _)| part)
        .ok_or_else(|| format!("missing {end:?} after {start:?}").into())
}

fn compact(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn fingerprint(s: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let mut id = String::with_capacity(64);
    for byte in Sha256::digest(s.as_bytes()) {
        write!(id, "{byte:02x}").expect("writing to a string");
    }
    id
}

fn edits(text: &str, changes: &[(&str, &str)]) -> Result<String> {
    changes
        .iter()
        .try_fold(text.to_owned(), |text, &(from, to)| once(&text, from, to))
}

fn run() -> Result {
    let args: Vec<_> = env::args().skip(1).collect();
    let (suite, checks) = args.split_first().ok_or("expected a verification suite")?;
    let root = env::current_dir()?;
    match suite.as_str() {
        "verus" => verus::run(&root, checks),
        "lean" => lean::run(&root, checks),
        "compilers" if checks.len() == 1 => compilers::build(&root, Path::new(&checks[0])),
        _ => Err(format!("unknown verification suite {suite:?}").into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("verification failed: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_projection_sites_fail() {
        assert!(once("let x = 1;", "let y", "").is_err());
        assert!(once("foo foo", "foo", "bar").is_err());
        assert_eq!(once("x = 1;", "1", "0").unwrap(), "x = 0;");
    }
}
