//! Boundaries shared by emitters that produce double-quoted strings with
//! backslash escapes. Each emitter handles its own comments and other syntax.

/// Keep the spans separate. Joining them can make two unrelated pieces of
/// code look like a single identifier.
pub(super) fn outside_strings(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let start = text.find('"').unwrap_or(text.len());
        let code = &text[..start];
        text = if start == text.len() {
            ""
        } else {
            &text[quoted_string_end(text.as_bytes(), start)..]
        };
        Some(code)
    })
}

pub(super) fn quoted_string_end(bytes: &[u8], start: usize) -> usize {
    debug_assert_eq!(bytes[start], b'"');
    let mut cursor = start + 1;
    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\\' => cursor = (cursor + 2).min(bytes.len()),
            b'"' => return cursor + 1,
            _ => cursor += 1,
        }
    }
    bytes.len()
}
