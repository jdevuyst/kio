//! Optional measurements owned by one check request. The package memo
//! shares the observer with its workers. No measurements enter a cache.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct Data {
    pub session: Option<Duration>,
    pub syntax_reused: usize,
    pub syntax_parsed: usize,
    pub exchanges: Option<Duration>,
    pub discovery: Duration,
    pub waits: Duration,
    pub phases: BTreeMap<&'static str, Duration>,
    pub modules: BTreeMap<PathBuf, Module>,
    pub preparation: Duration,
    pub calls: BTreeMap<Site, Counts>,
    active: BTreeMap<usize, (Site, Instant)>,
    #[cfg(feature = "surface")]
    next: usize,
}

pub(crate) enum Module {
    Pending,
    Reused {
        reason: &'static str,
        // Whole-package hits never entered the module scheduler.
        finished: Option<Instant>,
    },
    Checked {
        elapsed: Duration,
        reason: &'static str,
        dependency: Option<(String, Duration)>,
        ready: Duration,
        finished: Instant,
        failed: bool,
    },
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Site {
    pub name: String,
    pub location: String,
}

#[derive(Default)]
pub(crate) struct Counts {
    pub calls: usize,
    pub runs: usize,
    pub total: Duration,
    pub longest: Duration,
}

#[derive(Clone, Default)]
pub(crate) struct Recorder(Arc<Mutex<Data>>);

impl Recorder {
    pub fn access<T>(&self, visit: impl FnOnce(&mut Data) -> T) -> T {
        visit(&mut self.0.lock().expect("check timings lock"))
    }

    pub fn phase(&self, name: &'static str, elapsed: Duration) {
        self.access(|d| *d.phases.entry(name).or_default() += elapsed);
    }

    pub fn active(&self) -> Option<String> {
        self.access(|data| {
            let (site, start) = data.active.values().min_by_key(|(_, start)| *start)?;
            let elapsed = start.elapsed();
            (elapsed >= Duration::from_millis(500)).then(|| {
                format!(
                    "{} at {} ({:.1}s)",
                    site.name,
                    site.location,
                    elapsed.as_secs_f64()
                )
            })
        })
    }
}

#[cfg(feature = "surface")]
mod macros {
    use super::*;
    use crate::span::Span;

    pub(crate) struct Macros {
        pub recorder: Recorder,
        pub sources: BTreeMap<String, Source>,
    }

    pub(crate) struct Source {
        path: String,
        lines: Vec<usize>,
        // Store only non-ASCII character boundaries needed to convert byte
        // offsets to the scalar columns used in diagnostics.
        extra_bytes: Vec<usize>,
    }

    impl Source {
        pub fn new(path: String, text: &str) -> Self {
            let mut lines = vec![0];
            let mut extra_bytes = Vec::new();
            for (i, byte) in text.bytes().enumerate() {
                if byte == b'\n' {
                    lines.push(i + 1);
                } else if byte & 0xc0 == 0x80 {
                    extra_bytes.push(i);
                }
            }
            Self {
                path,
                lines,
                extra_bytes,
            }
        }

        fn location(&self, offset: usize) -> String {
            let line = self.lines.partition_point(|&start| start <= offset);
            let start = self.lines[line - 1];
            let extras = |n| self.extra_bytes.partition_point(|&i| i < n);
            let column = offset - start + 1 - (extras(offset) - extras(start));
            format!("{}:{line}:{column}", self.path)
        }
    }

    pub(crate) struct Evaluation<'a> {
        owner: &'a Recorder,
        id: usize,
    }

    impl Drop for Evaluation<'_> {
        fn drop(&mut self) {
            let end = Instant::now();
            self.owner.access(|data| {
                let (site, start) = data.active.remove(&self.id).expect("running macro");
                let elapsed = end.duration_since(start);
                let counts = data.calls.entry(site).or_default();
                counts.runs += 1;
                counts.total += elapsed;
                counts.longest = counts.longest.max(elapsed);
            });
        }
    }

    impl Macros {
        fn site(&self, caller: &str, provider: Option<&str>, name: &str, span: Span) -> Site {
            let location = self
                .sources
                .get(caller)
                .map(|s| s.location(span.start as usize))
                .unwrap_or_else(|| format!("{caller} at byte {}", span.start));
            Site {
                name: format!("{}.{}", provider.unwrap_or(caller), name),
                location,
            }
        }

        pub fn call(&self, caller: &str, provider: Option<&str>, name: &str, span: Span) {
            let site = self.site(caller, provider, name, span);
            self.recorder
                .access(|d| d.calls.entry(site).or_default().calls += 1);
        }

        pub fn evaluating(
            &self,
            caller: &str,
            provider: Option<&str>,
            name: &str,
            span: Span,
        ) -> Evaluation<'_> {
            let site = self.site(caller, provider, name, span);
            let id = self.recorder.access(|data| {
                let id = data.next;
                data.next += 1;
                data.active.insert(id, (site, Instant::now()));
                id
            });
            Evaluation {
                owner: &self.recorder,
                id,
            }
        }

        pub fn preparing(&self) -> Preparation<'_> {
            Preparation(&self.recorder, Instant::now())
        }
    }

    pub(crate) struct Preparation<'a>(&'a Recorder, Instant);
    impl Drop for Preparation<'_> {
        fn drop(&mut self) {
            let elapsed = self.1.elapsed();
            self.0.access(|d| d.preparation += elapsed);
        }
    }
}

#[cfg(feature = "surface")]
pub(crate) use macros::{Macros, Source};
