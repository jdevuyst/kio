use super::{literals, regex};
use std::path::Path;
use std::process::Command;

pub(super) fn doc(root: &Path, symbol: &str) -> Result<String, String> {
    let output = Command::new("go")
        .args(["doc", ".", symbol])
        .current_dir(root)
        .env("GO111MODULE", "on")
        .env("GOWORK", "off")
        .output()
        .map_err(|error| format!("running go doc for {symbol}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "go doc for {symbol} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    String::from_utf8(output.stdout).map_err(|error| format!("go doc for {symbol}: {error}"))
}

fn field_type<'a>(owner: &str, owner_docs: &'a str, field: &str) -> Result<&'a str, String> {
    let pattern = regex(&format!(
        r"(?m)^\s*{}\s+([A-Za-z0-9_]+)",
        fancy_regex::escape(field)
    ))?;
    pattern
        .captures(owner_docs)
        .map_err(|error| error.to_string())?
        .and_then(|captures| captures.get(1))
        .map(|selected| selected.as_str())
        .ok_or_else(|| format!("missing field {owner}.{field} in go doc"))
}

pub(super) fn members(
    root: &Path,
    package: &str,
    namespace: &str,
    member: &str,
    cases: &[&str],
) -> Result<(), String> {
    let package_docs = doc(root, package)?;
    let owner = field_type(package, &package_docs, namespace)?;
    let owner_docs = doc(root, owner)?;
    let (cases, remainder) = cases.as_chunks::<3>();
    if cases.is_empty() || !remainder.is_empty() {
        return Err(
            "expected Go field, required marker and forbidden marker for each member".into(),
        );
    }
    for &[field, required, forbidden] in cases {
        let symbol = format!("{}.{member}", field_type(owner, &owner_docs, field)?);
        literals(&doc(root, &symbol)?, &[required, "--", forbidden], &symbol)?;
    }
    Ok(())
}
