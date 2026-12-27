//! Map checked scratch positions back to the declarations in prompt order.
//! Generated calls, type annotations and wrappers have no source location.

use crate::span::Span;
use std::ops::Range;

#[derive(Default)]
pub(in crate::repl_core) struct Inputs {
    pub text: String,
    fragments: Vec<(Range<usize>, usize)>,
}

impl Inputs {
    pub(super) fn append(&mut self, input: &str) -> usize {
        let start = self.text.len();
        self.text.push_str(input);
        self.text.push('\n');
        start
    }

    pub(super) fn record(&mut self, generated: usize, input: usize, len: usize) {
        if len > 0 {
            self.fragments.push((generated..generated + len, input));
        }
    }

    pub(super) fn shift_after(&mut self, insertion: usize, len: usize) {
        if len == 0 {
            return;
        }
        for (range, _) in &mut self.fragments {
            if range.start >= insertion {
                range.start += len;
                range.end += len;
            }
        }
    }

    /// Join adjacent written fragments split by implicit calls. A span
    /// crossing reordered declarations stops at the first discontinuity.
    fn written_span(&self, span: Span) -> Option<Span> {
        if span.start == span.end {
            let at = self.original(span.start)?;
            return Some(Span::new(at, at));
        }
        let mut parts = self.fragments.iter().filter_map(|(range, input)| {
            let start = range.start.max(span.start as usize);
            let end = range.end.min(span.end as usize);
            (start < end).then(|| input + (start - range.start)..input + (end - range.start))
        });
        let mut written = parts.next()?;
        for part in parts {
            if written.end != part.start {
                break;
            }
            written.end = part.end;
        }
        Some(Span::new(written.start as u32, written.end as u32))
    }

    /// The renderer knows this module as `__scratch__`. Only labels
    /// referring to its exact checked path share the prompt's source map.
    pub(super) fn diagnostic_source<'a>(
        &'a self,
        diag: &mut crate::error::Diagnostic,
        path: &std::path::Path,
        checked: &'a str,
    ) -> &'a str {
        let primary = self.written_span(diag.span);
        if let Some(extra) = &mut diag.extra {
            let notes = &mut extra.notes;
            extra.secondary.retain_mut(|label| {
                if label.file.as_deref().is_some_and(|file| file != path) {
                    return true;
                }
                label.file = None;
                if primary.is_some() {
                    let Some(span) = self.written_span(label.span) else {
                        // A generated header has no user location.
                        notes.push(std::mem::take(&mut label.text));
                        return false;
                    };
                    label.span = span;
                }
                true
            });
        }
        let Some(span) = primary else {
            return checked;
        };
        diag.span = span;
        &self.text
    }

    #[cfg(feature = "repl")]
    pub(in crate::repl_core) fn first_written(&self, span: Span) -> Option<usize> {
        self.written_span(span).map(|span| span.start as usize)
    }

    #[cfg(feature = "repl")]
    pub(in crate::repl_core) fn generated(&self, input: usize) -> Option<u32> {
        self.fragments.iter().find_map(|(range, base)| {
            let delta = input.checked_sub(*base)?;
            (delta < range.len()).then(|| (range.start + delta) as u32)
        })
    }

    pub(in crate::repl_core) fn original(&self, offset: u32) -> Option<u32> {
        let offset = offset as usize;
        let i = self
            .fragments
            .partition_point(|(span, _)| span.end <= offset);
        let (span, input) = self.fragments.get(i)?;
        span.contains(&offset)
            .then(|| (input + (offset - span.start)) as u32)
    }
}

/// Positions of inserted calls are relative to the unexpanded input.
pub(super) struct Expansion {
    pub text: String,
    pub calls: Vec<usize>,
}

impl Expansion {
    pub(super) fn unchanged(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            calls: Vec::new(),
        }
    }

    pub(super) fn record(
        &self,
        inputs: &mut Inputs,
        start: usize,
        input: usize,
        range: Range<usize>,
    ) {
        let mut from = range.start;
        let mut shift = 0;
        for &at in &self.calls {
            if at >= range.end {
                break;
            }
            if at > from {
                inputs.record(
                    start + shift + from,
                    input + (from - range.start),
                    at - from,
                );
                from = at;
            }
            shift += "()".len();
        }
        inputs.record(
            start + shift + from,
            input + (from - range.start),
            range.end - from,
        );
    }
}
