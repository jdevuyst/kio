//! Document prose used for checking source references.

use super::fences::{Block, scan_blocks};

/// Return `source` with every visible or hidden fence replaced by
/// whitespace while preserving newlines and byte offsets.
///
/// Reference and directive processing operates on Kiodoc prose, not on
/// fenced examples. Blanking the whole fence also keeps reference-link
/// definitions in examples from overriding prose references.
pub fn blank_fences(source: &str) -> String {
    let fences = scan_blocks(source);
    if fences.is_empty() {
        return source.to_owned();
    }

    let ranges: Vec<(usize, usize)> = fences
        .iter()
        .filter_map(|block| match block {
            Block::Fence(fence) => Some((
                fence.source.span.start as usize,
                fence.source.span.end as usize,
            )),
            _ => None,
        })
        .collect();
    let mut out = String::with_capacity(source.len());
    for (offset, ch) in source.char_indices() {
        if ch != '\n'
            && ranges
                .iter()
                .any(|(start, end)| offset >= *start && offset < *end)
        {
            for _ in 0..ch.len_utf8() {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    out
}
