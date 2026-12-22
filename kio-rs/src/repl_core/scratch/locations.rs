//! Map checked scratch positions back to the declarations in prompt order.
//! Generated calls, type annotations and wrappers have no source location.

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

    #[cfg(feature = "repl")]
    pub(in crate::repl_core) fn first_written(&self, span: crate::span::Span) -> Option<usize> {
        // A prompt let is checked in a synthesized function. Its header
        // starts before the first character copied from the prompt.
        let start = span.start as usize;
        self.fragments.iter().find_map(|(range, input)| {
            let offset = start.max(range.start);
            (offset < range.end && offset < span.end as usize).then(|| input + offset - range.start)
        })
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
