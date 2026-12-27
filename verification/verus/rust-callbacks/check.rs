//! Project the matching-angle scan that places Rust callback bounds.
use super::{Expect, Subject};
use crate::{Result, once, split};

fn extract(source: &str, template: &str) -> Result<String> {
    let (_, start) = split(
        source,
        concat!(
            "fn matching_angle(bytes: &[u8], open: usize) -> Option<usize> {\n",
            "    debug_assert_eq!(bytes[open], b'<');\n",
        ),
    )?;
    let (body, _) = start
        .split_once("\n}")
        .ok_or("unterminated matching_angle")?;
    let (before, body) = split(body, "    while i < bytes.len() {\n")?;
    let (inner, after) = split(body, "\n    }\n")?;

    // Join the adjacent arms for the same byte. On a false guard no
    // intervening pattern can run, and the arrow arm must remain empty.
    let (previous, rest) = split(inner, "            b'>' if ")?;
    let (cond, bodies) = rest
        .split_once(" => {\n")
        .ok_or("expected guarded arrow arm")?;
    let (arrow, close) = split(bodies, "            }\n            b'>' => {\n")?;
    if arrow
        .lines()
        .map(str::trim)
        .any(|line| !line.is_empty() && !line.starts_with("//"))
    {
        return Err("review the guarded arrow arm".into());
    }
    let inner = format!(
        "{previous}            b'>' => if {cond} {{\n{arrow}            }} else {{\n{close}"
    );
    let proof = once(template, "    // INITIAL", before.trim_end())?;
    let proof = once(&proof, "        // ADVANCE", &inner)?;
    once(&proof, "    // END", after)
}

pub(super) fn check(subject: &Subject) -> Result {
    let source = subject.source("backends/rust/thread_safety.rs")?;
    let template = subject.template("angle.rs.in")?;
    let verify = |name: &str, code: &str, expected| {
        subject.verify(
            name,
            &extract(code, &template)?,
            &["--edition", "2024"],
            expected,
        )
    };
    verify("original", &source, Expect::Verified(3))?;
    let (start, rest) = split(&source, "fn matching_angle(")?;
    let (body, tail) = rest.split_once("\n}").ok_or("missing function end")?;
    for (name, old, new) in [
        (
            "arrow",
            "i > 0 && bytes[i - 1] == b'-'",
            "i > 0 && bytes[i - 1] == b'+'",
        ),
        ("inner", "if depth == 0", "if depth <= 1"),
        ("opening", "return Some(i);", "return Some(open);"),
    ] {
        let mutant = once(body, old, new)?;
        let text = format!("{start}fn matching_angle({mutant}\n}}{tail}");
        verify(
            name,
            &text,
            Expect::Rejected(&["error: postcondition not satisfied"]),
        )?;
    }
    Ok(())
}
