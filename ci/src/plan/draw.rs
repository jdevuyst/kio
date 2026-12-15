//! Draw hosts and tools independently of case traversal and scheduling.
//! The host draw precedes expansion into generation and tool assignments.
use super::Breadth;
use super::resolve::{Choices, Resolved};
use crate::sample::draw;
use crate::toolchain::Installation;

#[derive(Debug)]
pub struct CaseKey<'a> {
    pub scope: &'a str,
    pub phase: &'a str,
    pub corpus: &'a str,
    pub relative_name: &'a str,
    pub seed: u32,
}

#[derive(Debug)]
pub enum Runner<'a> {
    QuickJs,
    Tool(&'a Installation),
}

#[derive(Debug)]
pub struct Assignment<'a> {
    pub host: &'static str,
    pub baseline: &'static str,
    pub runner: Runner<'a>,
}

impl CaseKey<'_> {
    fn index(&self, choice: &[&str], count: usize) -> usize {
        let fields = [self.scope, self.phase, self.corpus, self.relative_name];
        let rank = draw(self.seed, fields.into_iter().chain(choice.iter().copied()));
        (rank % count as u64) as usize
    }
    fn backend(&self, count: usize) -> usize {
        self.index(&["host"], count)
    }
    fn environment(&self, host: &str, baseline: &str, count: usize) -> usize {
        self.index(&["tool", host, baseline], count)
    }
}

impl<'a> Resolved<'a> {
    /// For a case whose manifest can be specialized to each concrete
    /// baseline. None means no host in the pool applies to this case.
    pub fn ordinary_case(
        &self,
        key: &CaseKey<'_>,
        mut applicable: impl FnMut(&str) -> bool,
    ) -> Option<Vec<Assignment<'a>>> {
        let eligible: Vec<_> = self.hosts.iter().filter(|h| applicable(h.name)).collect();
        if eligible.is_empty() {
            return None;
        }
        let selected = match self.breadth {
            Breadth::All => &eligible[..],
            Breadth::Sample => std::slice::from_ref(&eligible[key.backend(eligible.len())]),
        };
        let mut work = Vec::new();
        for backend in selected {
            let host = backend.name;
            for &(baseline, ref choices) in &backend.baselines {
                let mut assign = |runner| {
                    work.push(Assignment {
                        host,
                        baseline,
                        runner,
                    })
                };
                match choices {
                    Choices::Embedded => assign(Runner::QuickJs),
                    Choices::Draw(tools) => {
                        let i = if tools.len() == 1 {
                            0
                        } else {
                            key.environment(host, baseline, tools.len())
                        };
                        assign(Runner::Tool(tools[i]));
                    }
                    Choices::Both(low, high) => {
                        assign(Runner::Tool(low));
                        assign(Runner::Tool(high));
                    }
                }
            }
        }
        Some(work)
    }
}
