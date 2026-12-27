//! The three views project one set of observations. Rendering happens after
//! the transient progress line has cleared, even when checking failed.

use crate::path_display::report_path;
use crate::timing::check::{Counts, Data, Module, Recorder, Site};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Overview,
    Modules,
    Macros,
}

pub(super) struct Report {
    view: View,
    start: Instant,
    pub recorder: Recorder,
}

impl Report {
    pub fn extract(args: Vec<String>) -> Result<(Option<Self>, Vec<String>), &'static str> {
        let mut result = None;
        let mut rest = Vec::new();
        for arg in args {
            let view = match arg.as_str() {
                "--timings" => View::Overview,
                "--timings=modules" => View::Modules,
                "--timings=macros" => View::Macros,
                value if value.starts_with("--timings=") => {
                    return Err("expected --timings, --timings=modules or --timings=macros");
                }
                _ => {
                    rest.push(arg);
                    continue;
                }
            };
            if result.is_some() {
                return Err("specify --timings only once");
            }
            result = Some(Self {
                view,
                start: Instant::now(),
                recorder: Recorder::default(),
            });
        }
        Ok((result, rest))
    }

    pub fn print(&self, root: &Path, prime_only: bool) {
        use std::io::Write as _;
        let elapsed = self.start.elapsed();
        let canonical = root.canonicalize().ok();
        let text = self.recorder.access(|data| {
            render(
                self.view,
                data,
                elapsed,
                canonical.as_deref().unwrap_or(root),
                prime_only,
            )
        });
        let _ = std::io::stderr().write_all(text.as_bytes());
    }
}

fn time(duration: Duration) -> String {
    if duration >= Duration::from_secs(1) {
        format!("{:.2} s", duration.as_secs_f64())
    } else if duration > Duration::ZERO && duration < Duration::from_micros(10) {
        "<0.01 ms".to_string()
    } else {
        format!("{:.2} ms", duration.as_secs_f64() * 1000.0)
    }
}

fn render(view: View, data: &Data, elapsed: Duration, root: &Path, prime_only: bool) -> String {
    let mut out = format!("\nCheck timings  {} elapsed\n", time(elapsed));
    if let Some(session) = data.session {
        writeln!(out, "  Session start or connection  {}", time(session)).unwrap();
        if let Some(exchanges) = data.exchanges {
            writeln!(
                out,
                "  Session requests  {}  (syntax trees: {} reused, {} parsed)",
                time(exchanges),
                data.syntax_reused,
                data.syntax_parsed
            )
            .unwrap();
        }
    }
    writeln!(
        out,
        "  Source discovery and parsing  {}",
        time(data.discovery)
    )
    .unwrap();
    for (name, duration) in &data.phases {
        writeln!(out, "  {name}  {}", time(*duration)).unwrap();
    }
    if prime_only {
        out.push_str("  Work can overlap.\n");
    } else {
        out.push_str("  Work can overlap. Module times include macro work.\n");
    }
    if data.syntax_reused != 0
        || data
            .modules
            .values()
            .any(|m| matches!(m, Module::Reused { .. }))
    {
        out.push_str("  For a fresh check, use --no-cache");
        if data.session.is_some() {
            out.push_str(" and omit --linger");
        }
        out.push_str(".\n");
    }
    modules(&mut out, view, &data.modules, root);
    if prime_only {
        if view == View::Macros {
            out.push_str("\nMacros  Kio′ has no macros.\n");
        }
        return out;
    }
    macros(&mut out, view, data);
    if view != View::Macros {
        out.push_str("  Use --timings=macros for every macro and call site.\n");
    }
    out
}

fn modules(out: &mut String, view: View, entries: &BTreeMap<PathBuf, Module>, root: &Path) {
    let mut timings = Vec::new();
    let mut reused = 0;
    let mut pending = 0;
    let mut dependency = Duration::ZERO;
    let mut ready = Duration::ZERO;
    for (path, status) in entries {
        match status {
            Module::Checked {
                elapsed,
                dependency: provider,
                ready: delay,
                ..
            } => {
                timings.push((std::cmp::Reverse(*elapsed), path, status));
                if let Some((_, wait)) = provider {
                    dependency += *wait;
                }
                ready += *delay;
            }
            Module::Pending => pending += 1,
            Module::Reused { .. } => reused += 1,
        }
    }
    write!(out, "\nModules  {} checked, {reused} reused", timings.len()).unwrap();
    if pending != 0 {
        write!(out, ", {pending} unvisited").unwrap();
    }
    out.push('\n');
    if !timings.is_empty() {
        writeln!(
            out,
            "  Across modules  {} until imports finished, {} from ready to start",
            time(dependency),
            time(ready)
        )
        .unwrap();
    }
    timings.sort_by_key(|(elapsed, path, _)| (*elapsed, *path));
    for (std::cmp::Reverse(elapsed), path, status) in timings
        .iter()
        .take(if view == View::Modules { usize::MAX } else { 3 })
    {
        let Module::Checked {
            reason,
            dependency,
            ready,
            failed,
            ..
        } = status
        else {
            unreachable!()
        };
        let suffix = if *failed { "  failed" } else { "" };
        writeln!(
            out,
            "  {:>10}  {}{suffix}",
            time(*elapsed),
            label(path, root)
        )
        .unwrap();
        if view == View::Modules {
            write!(out, "              {reason}").unwrap();
            if let Some((name, wait)) = dependency {
                write!(out, ", {} until {name} finished", time(*wait)).unwrap();
            }
            writeln!(out, ", {} from ready to start", time(*ready)).unwrap();
        }
    }
    if view == View::Modules {
        for (path, status) in entries {
            let why = match status {
                Module::Checked { .. } => continue,
                Module::Pending => "unvisited",
                Module::Reused { reason, .. } => reason,
            };
            writeln!(out, "  {why:>10}  {}", label(path, root)).unwrap();
        }
    } else if view == View::Overview {
        out.push_str("  Use --timings=modules for each module's status and waits.\n");
    }
}

pub(super) fn label(path: &Path, root: &Path) -> String {
    report_path(path.strip_prefix(root).unwrap_or(path))
}

#[derive(Default)]
struct Group<'a> {
    counts: Counts,
    sites: Vec<(&'a Site, &'a Counts)>,
}

fn macros(out: &mut String, view: View, data: &Data) {
    let mut groups = BTreeMap::<&str, Group>::new();
    let mut slowest = None;
    for (site, c) in &data.calls {
        let g = groups.entry(&site.name).or_default();
        g.counts.calls += c.calls;
        g.counts.runs += c.runs;
        g.counts.total += c.total;
        g.sites.push((site, c));
        if c.runs != 0 && slowest.is_none_or(|(_, t)| c.longest > t) {
            slowest = Some((site, c.longest));
        }
    }
    let mut sorted = groups.into_iter().collect::<Vec<_>>();
    sorted.sort_by_key(|(_, g)| std::cmp::Reverse(g.counts.total));
    if sorted.is_empty() {
        out.push_str("\nMacros  No calls processed in this check.\n");
        return;
    }
    writeln!(
        out,
        "\nMacros  {} shared preparation, {} waiting for shared results",
        time(data.preparation),
        time(data.waits)
    )
    .unwrap();
    let row = |out: &mut String, prefix: &str, name: &str, c: &Counts| {
        let calls = if c.calls == 1 { "call" } else { "calls" };
        let runs = if c.runs == 1 {
            "evaluation"
        } else {
            "evaluations"
        };
        writeln!(
            out,
            "  {prefix}{:>10}  {name}  ({} {calls}, {} {runs})",
            time(c.total),
            c.calls,
            c.runs
        )
        .unwrap();
    };
    for (name, g) in sorted
        .iter()
        .take(if view == View::Macros { usize::MAX } else { 3 })
    {
        row(out, "", name, &g.counts);
        if view == View::Macros {
            for (site, c) in &g.sites {
                row(out, "  ", &site.location, c);
            }
        }
    }
    if let Some((site, t)) = slowest {
        writeln!(
            out,
            "  Slowest evaluation  {}  {} at {}",
            time(t),
            site.name,
            site.location
        )
        .unwrap();
    }
}

pub(super) struct ImportTiming<'a> {
    clock: Instant,
    imports: BTreeMap<&'a str, std::collections::BTreeSet<&'a str>>,
    names: BTreeMap<&'a str, &'a Path>,
    observer: &'a Recorder,
}

impl<'a> ImportTiming<'a> {
    pub fn begin<P: super::ResolvePhase>(
        observer: &'a Recorder,
        package: &'a super::Package<P>,
        modules: &'a BTreeMap<super::PackageModuleKey, super::ModuleSummary>,
    ) -> Self {
        let imports = package.value_import_dependencies();
        let names = modules
            .iter()
            .map(|(key, m)| (key.as_str(), m.file_path.as_path()))
            .collect();
        Self {
            clock: Instant::now(),
            imports,
            names,
            observer,
        }
    }

    pub fn complete(
        &self,
        name: &str,
        module: &super::ModuleSummary,
        started: Instant,
        reused: bool,
        failed: bool,
    ) {
        let finished = Instant::now();
        self.observer.access(|data| {
            let status = if reused {
                Module::Reused {
                    reason: if module.typed_hit.is_some() {
                        "typed cache"
                    } else {
                        "validated package"
                    },
                    finished: Some(finished),
                }
            } else {
                let provider = self.imports[name]
                    .iter()
                    .filter_map(|&dep| match data.modules.get(self.names[dep])? {
                        Module::Checked { finished, .. }
                        | Module::Reused {
                            finished: Some(finished),
                            ..
                        } => Some((dep, *finished)),
                        _ => None,
                    })
                    .max_by_key(|(_, end)| *end);
                let ready_at = provider.map_or(self.clock, |(_, at)| at);
                Module::Checked {
                    elapsed: finished.duration_since(started),
                    reason: if module.typed_miss {
                        "no matching typed result"
                    } else {
                        "typed cache unavailable"
                    },
                    dependency: provider
                        .map(|(dep, at)| (dep.to_owned(), at.duration_since(self.clock))),
                    ready: started.saturating_duration_since(ready_at),
                    finished,
                    failed,
                }
            };
            data.modules.insert(module.file_path.clone(), status);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_advice_depends_on_the_language_even_when_no_calls_ran() {
        let timings = |view, prime_only| {
            render(
                view,
                &Data::default(),
                Duration::ZERO,
                Path::new("."),
                prime_only,
            )
        };
        for view in [View::Overview, View::Modules] {
            assert!(!timings(view, true).contains("macro"));
            assert!(timings(view, false).contains("--timings=macros"));
        }
        assert!(timings(View::Macros, true).contains("Kio′ has no macros"));
        assert!(timings(View::Macros, false).contains("No calls processed"));
    }
}
