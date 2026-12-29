//! Progress and the final report come from the same set of obligations.
use super::{Task, Verdict};
use crate::presentation::{Progress, plain, span};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, IsTerminal},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

pub(super) fn count(n: usize) -> String {
    format!("{n} {}", if n == 1 { "check" } else { "checks" })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Display {
    Terminal,
    Log,
    Detailed,
    Final,
}

impl Display {
    pub(super) fn for_run(options: &super::options::Options<'_>) -> Self {
        if options.no_live {
            Self::Final
        } else if options.detailed {
            Self::Detailed
        } else if options.output == super::options::Output::Compare
            && crate::presentation::interactive()
        {
            Self::Terminal
        } else {
            Self::Log
        }
    }

    pub(super) fn live(self) -> bool {
        self != Self::Final
    }

    fn interval(self) -> Duration {
        if self == Self::Terminal {
            Duration::from_secs(1)
        } else if io::stderr().is_terminal() {
            Duration::from_secs(5)
        } else {
            Duration::from_secs(60)
        }
    }

    fn update(self, progress: &mut Progress, line: &str) {
        if self == Self::Terminal {
            progress.show(line);
        } else {
            eprintln!("{line}");
        }
    }
}

// Cargo can wait for a permit or build tools before any case can start.
// Dropping the sender wakes the reporter even on an error or unwind.
pub(super) fn preparing<T>(
    display: Display,
    started: Instant,
    monitor: &mut super::limits::Monitor,
    work: impl FnOnce() -> T,
) -> T {
    if !display.live() {
        return work();
    }
    std::thread::scope(|scope| {
        let (_stop, done) = std::sync::mpsc::channel::<()>();
        let interval = display.interval();
        let reporter = std::thread::Builder::new().spawn_scoped(scope, move || {
            let mut line = Progress::default();
            let mut next = Instant::now() + interval;
            let cadence = Duration::from_secs(5);
            let mut sample = Instant::now() + cadence;
            while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(
                next.min(sample).saturating_duration_since(Instant::now())
            ) {
                let now = Instant::now();
                if now >= sample {
                    line.clear();
                    monitor.refresh(true);
                    sample = now + cadence;
                }
                if now >= next {
                    display.update(&mut line, &format!(
                        "{}s elapsed  preparing compiler and runner binaries before the first check",
                        started.elapsed().as_secs()
                    ));
                    next = now + interval;
                }
            }
        });
        if let Err(error) = reporter {
            eprintln!("Cannot report tool preparation progress: {error}");
        }
        work()
    })
}

pub(super) enum Event<'a> {
    Started(&'a str, Instant, Option<kio_ci_scheduler::JobProbe>),
    Deferred(&'a str, String),
    Retrying(&'a str, Instant),
    Finished(&'a str, Verdict, Option<super::workers::Timing>),
}

enum State {
    Pending,
    Active(Instant),
    Deferred,
    Retrying(Instant),
    Done(Verdict),
}

pub(super) struct Results<'a>(BTreeMap<&'a str, State>);

impl<'a> Results<'a> {
    pub fn new(ids: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut rows = BTreeMap::new();
        for id in ids {
            if rows.insert(id, State::Pending).is_some() {
                return Err(format!("duplicate obligation {id}"));
            }
        }
        if rows.is_empty() {
            return Err("no checks selected".into());
        }
        Ok(Self(rows))
    }

    fn start(&mut self, id: &str, now: Instant) -> Result<(), String> {
        let slot = self
            .0
            .get_mut(id)
            .ok_or_else(|| format!("unexpected start {id}"))?;
        if !matches!(slot, State::Pending) {
            return Err(format!("duplicate start {id}"));
        }
        *slot = State::Active(now);
        Ok(())
    }

    fn record(&mut self, id: &str, verdict: Verdict) -> Result<(), String> {
        let slot = self
            .0
            .get_mut(id)
            .ok_or_else(|| format!("unexpected result {id}"))?;
        match slot {
            State::Pending | State::Deferred => return Err(format!("result before start {id}")),
            State::Done(_) => return Err(format!("duplicate result {id}")),
            State::Active(_) | State::Retrying(_) => *slot = State::Done(verdict),
        }
        Ok(())
    }

    fn progress(
        &self,
        now: Instant,
        started: Instant,
        last: Instant,
        terminal: bool,
        estimate: &str,
    ) -> String {
        let mut failed = 0;
        let mut queued = 0;
        let mut done = 0;
        let mut oldest = None;
        for (&id, state) in &self.0 {
            match state {
                State::Pending | State::Deferred => queued += 1,
                State::Done(result) => {
                    done += 1;
                    failed += usize::from(result.is_err());
                }
                State::Active(t) | State::Retrying(t) => {
                    if oldest.is_none_or(|(first, _)| *t < first) {
                        oldest = Some((*t, id));
                    }
                }
            }
        }
        let total = self.0.len();
        let active = total - done - queued;
        let age = |t| now.duration_since(t).as_secs();
        if terminal {
            let mut line = format!("{done}/{total} done");
            if failed != 0 {
                line.push_str(&format!("  {failed} failed"));
            }
            line.push_str(&format!(
                "  {active} active  {} elapsed{estimate}",
                span(age(started))
            ));
            if let Some((time, id)) = oldest {
                line.push_str(&format!("  {} {id}", span(age(time))));
            }
            return line;
        }
        let mut line = format!(
            "{}s elapsed  {done}/{total} done  {active} active  {queued} queued",
            age(started)
        );
        if let Some((time, id)) = oldest {
            line.push_str(&format!(
                "  {}s since progress  longest {id} ({}s)",
                age(last),
                age(time)
            ));
        }
        line.push_str(estimate);
        line
    }

    // Worker times include waits after dispatch. Use current throughput for
    // the queue and keep the longest active job visible in both bounds.
    fn remaining(
        &self,
        now: Instant,
        since: Instant,
        forecast: &super::history::Forecast<'_>,
    ) -> Option<(u64, u64)> {
        let mut finished = 0;
        let mut longest_queued = 0u128;
        let mut progress = 0u128;
        let mut total = [0u128; 2];
        let mut longest = [0u128; 2];
        for (&id, state) in &self.0 {
            let &[low, median, high] = forecast.times.get(id)?;
            let age = match state {
                State::Done(Ok(_)) => {
                    finished += 1;
                    progress += u128::from(median);
                    continue;
                }
                State::Pending => {
                    longest_queued = longest_queued.max(u128::from(high));
                    0
                }
                State::Active(start) => now.duration_since(*start).as_micros(),
                State::Done(Err(_)) | State::Deferred | State::Retrying(_) => return None,
            };
            if age >= u128::from(high) {
                return None;
            }
            // A long running job is already doing part of the work.
            // Bound its credit by the shortest observed worker time.
            progress += age.min(u128::from(low));
            for (i, value) in [low, high].into_iter().enumerate() {
                let left = u128::from(value).saturating_sub(age);
                total[i] += left;
                longest[i] = longest[i].max(left);
            }
        }
        let workers = forecast.workers;
        if finished < workers || progress == 0 || total[1] == 0 {
            return None;
        }
        // At full utilization one worker's share is the shortest estimate.
        // Slower observed progress widens the range, up to serial execution.
        let lower = longest[0].max(total[0] / workers as u128);
        let elapsed = now.duration_since(since).as_micros();
        let paced = total[1].checked_mul(elapsed)? / progress;
        // Only a queued job can still start last. An active job overlaps
        // the queue and may determine the finish by itself.
        let upper = if longest_queued == 0 {
            longest[1]
        } else {
            let share = total[1].div_ceil(workers as u128).max(paced);
            longest[1].max(share + longest_queued).min(total[1])
        };
        let range = (u64::try_from(lower).ok()?, u64::try_from(upper).ok()?);
        (lower >= 1_000_000).then_some(range)
    }

    pub fn collect(
        &mut self,
        events: Receiver<Event<'_>>,
        mut history: Option<&mut super::history::History<'_>>,
        mut monitor: Option<&mut super::limits::Monitor>,
        run: &mut super::observations::Run,
        mut logs: Option<&mut super::logs::Logs>,
    ) -> Result<(), String> {
        let display = run.display;
        let interval = display.interval();
        let live = display.live();
        let mut progress = Progress::default();
        let started = run.started;
        let dispatch = run.dispatch;
        let mut last = dispatch;
        let mut next = dispatch + interval;
        // Compare the same cadence in a terminal and a redirected run.
        // Sample children on this existing receiver, never a thread per child.
        let cadence = Duration::from_secs(5);
        let mut sample = dispatch + cadence;
        let mut probes = BTreeMap::new();
        let period = Duration::from_millis(250);
        let mut poll = dispatch + period;
        loop {
            let wake = if history.is_some() || monitor.is_some() || run.stats {
                next.min(sample)
            } else {
                next
            };
            let wake = if probes.is_empty() {
                wake
            } else {
                wake.min(poll)
            };
            let event = events.recv_timeout(wake.saturating_duration_since(Instant::now()));
            if let (Some(logs), Ok(observed)) = (&mut logs, &event) {
                logs.observe(observed);
            }
            match event {
                Ok(Event::Started(id, time, probe)) => {
                    self.start(id, time)?;
                    if display == Display::Detailed {
                        eprintln!(
                            "{:.3}s START {id}",
                            time.saturating_duration_since(started).as_secs_f64()
                        );
                    }
                    if let Some(probe) = probe
                        && (run.stats || history.is_some())
                    {
                        probes.insert(id, (probe, super::observations::Resources::default()));
                    }
                }
                Ok(Event::Deferred(id, reason)) => {
                    probes.remove(id);
                    if let Some(history) = history.as_deref_mut() {
                        history.forecast.times.clear();
                    }
                    let Some(slot @ State::Active(_)) = self.0.get_mut(id) else {
                        return Err(format!("unexpected interruption {id}"));
                    };
                    *slot = State::Deferred;
                    last = Instant::now();
                    if live {
                        progress.clear();
                        eprintln!("DEFER {id}: {reason}");
                    }
                }
                Ok(Event::Retrying(id, now)) => {
                    let Some(slot @ State::Deferred) = self.0.get_mut(id) else {
                        return Err(format!("unexpected retry {id}"));
                    };
                    *slot = State::Retrying(now);
                    last = now;
                    if live {
                        progress.clear();
                        eprintln!("RETRY {id} in isolation");
                    }
                }
                Ok(Event::Finished(id, result, timing)) => {
                    let observation = probes.remove(id);
                    if result.is_ok()
                        && let Some(timing) = timing
                        && let Some((job, mut resources)) = observation
                    {
                        resources.queue_us = job.waited().as_micros() as u64;
                        resources.occupied_us = timing.occupied.as_micros().max(1) as u64;
                        if run.stats {
                            run.measured(id, &timing, resources);
                        }
                        if let Some(history) = history.as_deref_mut() {
                            history.observe(id, resources);
                            if let Some(service) = timing.service {
                                history.record(id, service);
                            }
                        }
                    }
                    last = Instant::now();
                    if live && let Err(reason) = &result {
                        progress.clear();
                        let reason = plain(reason);
                        if display == Display::Terminal {
                            eprintln!("\x1b[1;31mFAIL\x1b[0m {id}\n{reason}");
                        } else {
                            eprintln!("FAIL {id}\n{reason}");
                        }
                    }
                    if display == Display::Detailed
                        && let Ok(detail) = &result
                    {
                        println!("PASS {id}: {detail}");
                    }
                    self.record(id, result)?;
                }
                Err(RecvTimeoutError::Timeout) => (),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            let now = Instant::now();
            if now >= poll {
                for (probe, resources) in probes.values_mut() {
                    if let Some(bytes) = probe.memory_bytes() {
                        resources.peak_bytes = resources.peak_bytes.max(Some(bytes));
                        resources.samples = resources.samples.saturating_add(1);
                    }
                }
                poll = now + period;
            }
            if now >= sample
                && let Some(monitor) = monitor.as_deref_mut()
            {
                progress.clear();
                monitor.refresh(true);
            }
            let mut range = None;
            if let Some(data) = history.as_deref_mut()
                && (now >= sample || (now >= next && live))
                && monitor.as_ref().is_none_or(|m| m.unchanged())
            {
                range = self.remaining(now, dispatch, &data.forecast);
            }
            if now >= sample {
                if history.is_some() || run.stats {
                    run.monitor.tick(now.duration_since(dispatch), range);
                }
                sample = now + cadence;
            }
            if now >= next {
                if live {
                    let estimate = range.map_or_else(String::new, |(lower, upper)| {
                        let lo = lower / 1_000_000;
                        let hi = upper.div_ceil(1_000_000);
                        if lo == hi {
                            format!("  about {lo}s left")
                        } else {
                            format!("  about {lo}–{hi}s left")
                        }
                    });
                    let line =
                        self.progress(now, started, last, display == Display::Terminal, &estimate);
                    display.update(&mut progress, &line);
                }
                next = now + interval;
            }
        }
    }

    fn finish(self) -> Result<Vec<(&'a str, Verdict)>, String> {
        self.0
            .into_iter()
            .map(|(id, state)| match state {
                State::Done(verdict) => Ok((id, verdict)),
                _ => Err(format!("missing result {id}")),
            })
            .collect()
    }

    pub fn report(
        self,
        plan: &BTreeMap<String, Task>,
        display: Display,
        elapsed: Duration,
        replay: &[String],
    ) -> Result<i32, String> {
        let terminal = display == Display::Terminal;
        let mut failures = Vec::new();
        for (id, verdict) in self.finish()? {
            match verdict {
                Ok(_) if display == Display::Detailed => (),
                Ok(detail) if !terminal => println!("PASS {id}: {detail}"),
                Ok(detail) if plan.len() <= 8 => println!("\x1b[32mPASS\x1b[0m {id}: {detail}"),
                Ok(_) => (),
                Err(error) => {
                    if !display.live() {
                        eprintln!("FAIL {id}\n{}", plain(&error));
                    }
                    failures.push(id);
                }
            }
        }
        if terminal {
            let passed = plan.len() - failures.len();
            let failed = failures.len();
            let color = if failed == 0 { 32 } else { 31 };
            let duration = if elapsed.as_secs() >= 60 {
                span(elapsed.as_secs())
            } else {
                format!("{:.2}s", elapsed.as_secs_f64())
            };
            eprintln!("\x1b[1;{color}m{passed} passed  {failed} failed\x1b[0m  {duration}");
            if plan.len() > 8 && failed == 0 {
                eprintln!("Use --detailed to see each result or --keep-logs to save it.");
            }
        } else {
            eprintln!(
                "{} finished, {} failed in {:.2}s",
                count(plan.len()),
                failures.len(),
                elapsed.as_secs_f64()
            );
        }
        if failures.is_empty() {
            return Ok(0);
        }
        if matches!(replay, [path] if path.starts_with("baseline/")) {
            // An ordinary emissions retry could pick a different runtime.
            eprintln!("Repeat this baseline with the same host program and pins:");
            print_command(replay.iter().map(String::as_str));
        } else if failures.len() == plan.len() {
            eprintln!("Every check failed. Repeat the run with the same tools:");
            print_command(replay.iter().map(String::as_str));
        } else {
            eprintln!("Rerun failed checks with the same tools:");
            let retries = failures.into_iter().map(|id| match &plan[id] {
                Task::Case(job) => {
                    let mut flags = job.retry_options(replay);
                    if job.uses_runner_cache() {
                        flags.extend(
                            replay
                                .iter()
                                .filter(|arg| arg.starts_with("--cache-base="))
                                .cloned(),
                        );
                    }
                    (job.case_name(id), flags)
                }
                Task::Repository(super::Operation::FormatComments(batch)) => {
                    (id, batch.retry_options())
                }
                Task::Repository(_) => (id, Vec::new()),
            });
            for (flags, ids) in retry_groups(retries) {
                let settings = replay.iter().map(String::as_str).filter(|s| {
                    matches!(
                        *s,
                        "--scheduler-stats"
                            | "--detailed"
                            | "--no-history"
                            | "--keep-logs"
                            | "--keep-failed"
                    ) || s.starts_with("--jobs=")
                        || s.starts_with("--scheduler-compiler-jobs=")
                        || s.starts_with("--memory=")
                });
                print_command(
                    ids.into_iter()
                        .chain(flags.iter().map(String::as_str))
                        .chain(settings),
                );
            }
        }
        Ok(1)
    }
}

// A failed host job can already repeat the source check, even though
// its tool selection puts it in a different command from lint jobs.
fn retry_groups<'a>(
    retries: impl IntoIterator<Item = (&'a str, Vec<String>)>,
) -> BTreeMap<Vec<String>, BTreeSet<&'a str>> {
    let mut groups = BTreeMap::<_, BTreeSet<_>>::new();
    let mut covered = BTreeSet::new();
    for (name, flags) in retries {
        if !flags.iter().any(|flag| flag == "--lint-only")
            && (flags.iter().any(|flag| flag == "--also-lint")
                || name
                    .split_once('/')
                    .and_then(|(suite, _)| super::selection::Suite::named(suite))
                    .is_some_and(|suite| suite.source_checks() && !suite.golden()))
        {
            covered.insert(name);
        }
        groups.entry(flags).or_default().insert(name);
    }
    groups.retain(|flags, names| {
        if flags.iter().any(|flag| flag == "--lint-only") {
            names.retain(|name| !covered.contains(name));
        }
        !names.is_empty()
    });
    groups
}

fn print_command<'a>(args: impl Iterator<Item = &'a str>) {
    eprintln!("  {}", command(args));
}

pub(super) fn command<'a>(args: impl Iterator<Item = &'a str>) -> String {
    let command = args.map(quote).collect::<Vec<_>>().join(" ");
    format!("kio-ci test run {command}")
}

// The repository uses POSIX shells, including Git Bash on Windows.
// Commands are for display only. Never pass rendered text to a shell.
fn quote(name: &str) -> String {
    if name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_/.@=,:".contains(&b))
    {
        name.into()
    } else {
        format!("'{}'", name.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_failures_keep_exact_retries_across_tool_selections() {
        let sources = vec!["--lint-only".to_owned()];
        let js = vec![
            "--impls=js".to_owned(),
            "--also-lint".to_owned(),
            "--compare-kio-prime".to_owned(),
        ];
        let ts = vec!["--impls=ts".to_owned(), "--impl-version=upper".to_owned()];
        let retries = [
            ("goldens/a", sources.clone()),
            ("goldens/a", js.clone()),
            ("goldens/a", js.clone()),
            ("goldens/a", ts.clone()),
            ("goldens/source", sources.clone()),
            ("goldens/full", js.clone()),
            ("poc/b", ts.clone()),
            ("poc/b", sources.clone()),
            ("repo-lint", Vec::new()),
        ];
        let expected = BTreeMap::from([
            (js, BTreeSet::from(["goldens/a", "goldens/full"])),
            (ts, BTreeSet::from(["goldens/a", "poc/b"])),
            (sources, BTreeSet::from(["goldens/source"])),
            (Vec::new(), BTreeSet::from(["repo-lint"])),
        ]);
        assert_eq!(retry_groups(retries.clone()), expected);
        assert_eq!(retry_groups(retries.into_iter().rev()), expected);
    }

    #[test]
    fn a_source_failure_is_only_covered_by_a_retry_that_checks_sources() {
        let source = ("goldens/a", vec!["--lint-only".to_owned()]);
        let compare = ("goldens/a", vec!["--compare-kio-prime".to_owned()]);
        assert_eq!(retry_groups([source.clone(), compare]).len(), 2);
        let checked = ("goldens/a", vec!["--also-lint".to_owned()]);
        let groups = retry_groups([source, checked.clone()]);
        assert_eq!(
            groups,
            BTreeMap::from([(checked.1, BTreeSet::from([checked.0]))])
        );
    }

    #[test]
    fn estimate_tracks_the_slow_tail_and_disappears_after_an_overrun() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut batch = Results::new(["a", "b", "c", "d"]).unwrap();
        let mut forecast = super::super::history::Forecast {
            workers: 2,
            times: ["a", "b", "c", "d"]
                .into_iter()
                .map(|id| (id, [8_000_000, 10_000_000, 12_000_000]))
                .collect(),
        };
        batch.start("a", start).unwrap();
        batch.start("b", start).unwrap();
        assert_eq!(batch.remaining(at(2), start, &forecast), None);
        batch.record("a", Ok(String::new())).unwrap();
        batch.record("b", Ok(String::new())).unwrap();
        batch.start("c", at(10)).unwrap();
        batch.start("d", at(10)).unwrap();
        assert_eq!(
            batch.remaining(at(12), start, &forecast),
            Some((6_000_000, 10_000_000))
        );
        batch.record("c", Ok(String::new())).unwrap();
        assert_eq!(
            batch.remaining(at(15), start, &forecast),
            Some((3_000_000, 7_000_000))
        );
        assert_eq!(batch.remaining(at(22), start, &forecast), None);
        forecast.times.remove("d");
        assert_eq!(batch.remaining(at(15), start, &forecast), None);
    }

    #[test]
    fn estimates_allow_for_slower_throughput_and_never_guess_through_retries() {
        let start = Instant::now();
        let ids = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let forecast = super::super::history::Forecast {
            workers: 2,
            times: ids.into_iter().map(|id| (id, [10_000_000; 3])).collect(),
        };
        let mut batch = Results::new(ids).unwrap();
        for id in ["a", "b"] {
            batch.start(id, start).unwrap();
            batch.record(id, Ok(String::new())).unwrap();
        }
        let later = start + Duration::from_secs(20);
        batch.start("c", later).unwrap();
        batch.start("d", later).unwrap();
        assert_eq!(
            batch.remaining(later, start + Duration::from_secs(10), &forecast),
            Some((30_000_000, 40_000_000))
        );
        assert_eq!(
            batch.remaining(later, start, &forecast),
            Some((30_000_000, 60_000_000))
        );
        batch.0.insert("c", State::Deferred);
        assert_eq!(batch.remaining(later, start, &forecast), None);
        batch.0.insert("c", State::Retrying(later));
        assert_eq!(batch.remaining(later, start, &forecast), None);
        batch.record("c", Err("failed".into())).unwrap();
        assert_eq!(batch.remaining(later, start, &forecast), None);
    }

    #[test]
    fn a_long_active_job_overlaps_the_rest_of_the_queue() {
        let ids = ["a", "b", "c", "d", "e", "f"];
        let mut times = ids
            .into_iter()
            .map(|id| (id, [10_000_000; 3]))
            .collect::<BTreeMap<_, _>>();
        times.insert("c", [20_000_000; 3]);
        let forecast = super::super::history::Forecast { workers: 2, times };
        let start = Instant::now();
        let mut batch = Results::new(ids).unwrap();
        for id in ["a", "b"] {
            batch.start(id, start).unwrap();
            batch.record(id, Ok(String::new())).unwrap();
        }
        batch.start("c", start + Duration::from_secs(10)).unwrap();
        batch.start("d", start + Duration::from_secs(10)).unwrap();
        assert_eq!(
            batch.remaining(start + Duration::from_secs(18), start, &forecast),
            Some((17_000_000, 27_000_000))
        );
    }

    #[test]
    fn progress_counts_unfinished_work_and_keeps_reporting_the_last_job() {
        let mut batch = Results::new(["a", "b", "c"]).unwrap();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        batch.start("b", at(2)).unwrap();
        batch.start("a", at(3)).unwrap();
        batch.record("a", Ok("done".into())).unwrap();
        assert_eq!(
            batch.progress(at(20), start, at(5), false, ""),
            "20s elapsed  1/3 done  1 active  1 queued  15s since progress  longest b (18s)"
        );
        batch.start("c", at(21)).unwrap();
        batch.record("c", Err("failed".into())).unwrap();
        assert_eq!(
            batch.progress(at(90), start, at(22), false, ""),
            "90s elapsed  2/3 done  1 active  0 queued  68s since progress  longest b (88s)"
        );
        assert_eq!(
            batch.progress(at(90), start, at(22), true, "  about 2s left"),
            "2/3 done  1 failed  1 active  1m30s elapsed  about 2s left  1m28s b"
        );
        assert_eq!(batch.finish().unwrap_err(), "missing result b");
    }

    #[test]
    fn interrupted_work_stays_incomplete_until_the_serial_result_arrives() {
        use std::sync::mpsc::channel;
        let start = Instant::now();
        let mut results = Results::new(["case"]).unwrap();
        let mut observe = |events: Vec<Event<'_>>| {
            let (tx, rx) = channel();
            for event in events {
                tx.send(event).unwrap();
            }
            drop(tx);
            results.collect(
                rx,
                None,
                None,
                &mut super::super::observations::Run::new(Display::Final, start, false),
                None,
            )
        };
        observe(vec![
            Event::Started("case", start, None),
            Event::Deferred("case", "denied".into()),
        ])
        .unwrap();
        assert!(observe(vec![Event::Finished("case", Ok("ok".into()), None)]).is_err());
        observe(vec![Event::Retrying("case", start)]).unwrap();
        assert!(observe(vec![Event::Deferred("case", "denied again".into())]).is_err());
        assert_eq!(results.finish().unwrap_err(), "missing result case");
    }

    #[test]
    fn literal_reruns_preserve_shell_metacharacters() {
        assert_eq!(
            quote("golden-compile/two words'$(x)"),
            r"'golden-compile/two words'\''$(x)'"
        );
    }

    #[test]
    fn results_have_to_match_the_plan_by_identity() {
        assert!(Results::new([]).is_err());
        assert!(Results::new(["a", "a"]).is_err());
        let mut batch = Results::new(["a", "b"]).unwrap();
        assert!(batch.record("a", Ok(String::new())).is_err());
        batch.start("b", Instant::now()).unwrap();
        assert!(batch.start("b", Instant::now()).is_err());
        batch.record("b", Ok("ran".into())).unwrap();
        assert!(batch.record("b", Ok(String::new())).is_err());
        assert!(batch.record("c", Ok(String::new())).is_err());
        assert_eq!(batch.finish().unwrap_err(), "missing result a");
    }

    #[test]
    fn reverse_completion_preserves_failures_and_report_order() {
        let mut batch = Results::new(["a", "b"]).unwrap();
        for id in ["a", "b"] {
            batch.start(id, Instant::now()).unwrap();
        }
        batch.record("b", Ok("ran".into())).unwrap();
        batch.record("a", Err("cancelled".into())).unwrap();
        assert_eq!(
            batch.finish().unwrap(),
            [("a", Err("cancelled".into())), ("b", Ok("ran".into()))]
        );
    }
}
