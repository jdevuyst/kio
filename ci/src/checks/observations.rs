//! Machine-wide readings describe the run. Individual samples belong
//! only to the worker that observed them. Neither affects verdicts.
use kio_ci_scheduler::LoadSample;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

mod timing;

/// Live accounting spans both the initial pass and any isolated retries.
/// Publishing scheduling history is independent of reporting this run.
pub(super) struct Run {
    pub display: super::results::Display,
    pub stats: bool,
    pub started: Instant,
    pub dispatch: Instant,
    pub monitor: Monitor,
    timings: BTreeMap<String, timing::Job>,
}

impl Run {
    pub fn new(display: super::results::Display, started: Instant, stats: bool) -> Self {
        Self {
            display,
            started,
            stats,
            dispatch: Instant::now(),
            monitor: Monitor::default(),
            timings: BTreeMap::new(),
        }
    }

    pub fn measured(&mut self, id: &str, timing: &super::workers::Timing, resources: Resources) {
        let job = timing::Job::new(self.dispatch, timing, resources);
        self.timings.insert(id.to_owned(), job);
    }

    pub fn finish(
        mut self,
        elapsed: Duration,
        workers: usize,
        usage: Usage,
        plan: &BTreeMap<String, super::Task>,
        logs: Option<&mut super::logs::Logs>,
    ) -> Observations {
        self.monitor.finish(elapsed);
        let summary = self.monitor.summary;
        if self.stats {
            let preparation = self.dispatch.duration_since(self.started);
            eprintln!("{}", summary.describe(preparation, elapsed, workers, usage));
            if let Some(mean) = self.monitor.total_busy.checked_div(summary.cpu_intervals) {
                eprintln!(
                    "CPU        {mean}% busy on the visible system over {} sampled intervals",
                    summary.cpu_intervals
                );
            }
            timing::report(&self.timings, plan, workers, logs);
        }
        summary
    }
}

#[derive(Default)]
pub(super) struct Usage {
    pub occupied: Duration,
    pub waiting: Duration,
    pub compiler: Duration,
}

impl Observations {
    fn describe(
        &self,
        preparation: Duration,
        elapsed: Duration,
        workers: usize,
        usage: Usage,
    ) -> String {
        let elapsed = elapsed.as_secs_f64();
        let occupancy = if elapsed == 0.0 {
            "unavailable".to_owned()
        } else {
            format!("{:.2} of {workers}", usage.occupied.as_secs_f64() / elapsed)
        };
        let pressure = match (self.load_samples, self.min_available_pct) {
            (0, _) | (_, None) => "unavailable".to_owned(),
            (n, Some(free)) => format!(
                "{}/{n} samples constrained, {free}% minimum available, {} unavailable",
                self.constrained_samples,
                self.ticks - n
            ),
        };
        format!(
            "Scheduler  {:.2}s preparation, {elapsed:.2}s checks, {occupancy} workers occupied on average\n\
             Workers    {:.2}s combined, including {:.2}s waiting directly for permits ({:.2}s for compilers)\n\
             Memory     {pressure}",
            preparation.as_secs_f64(),
            usage.occupied.as_secs_f64(),
            usage.waiting.as_secs_f64(),
            usage.compiler.as_secs_f64()
        )
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observations {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub jobs: std::collections::BTreeMap<u64, Resources>,
    elapsed_ms: u64,
    ticks: u64,
    load_samples: u64,
    constrained_samples: u64,
    min_available_pct: Option<u8>,
    peak_busy_pct: Option<u8>,
    cpu_intervals: u64,
    predictions: u64,
    first: Option<Prediction>,
    last: Option<Prediction>,
    max_shift_ms: u64,
    total_shift_ms: u64,
}

#[derive(Default, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Resources {
    // Zero means this record predates worker timings.
    #[serde(default)]
    pub occupied_us: u64,
    pub queue_us: u64,
    pub peak_bytes: Option<u64>,
    pub samples: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Prediction {
    at_ms: u64,
    earliest_finish_ms: u64,
    latest_finish_ms: u64,
}

impl Prediction {
    fn midpoint(&self) -> u64 {
        self.earliest_finish_ms.midpoint(self.latest_finish_ms)
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    previous: Option<LoadSample>,
    total_busy: u64,
    pub summary: Observations,
}

impl Monitor {
    pub fn tick(&mut self, elapsed: Duration, remaining_us: Option<(u64, u64)>) {
        let sample = LoadSample::read();
        let stats = &mut self.summary;
        stats.ticks += 1;
        if let Some(current) = sample {
            stats.load_samples += 1;
            stats.constrained_samples += u64::from(current.constrained());
            let free = current.available_percent();
            stats.min_available_pct = Some(stats.min_available_pct.unwrap_or(free).min(free));
            if let Some(busy) = self
                .previous
                .and_then(|from| current.busy_percent_since(from))
            {
                stats.cpu_intervals += 1;
                self.total_busy += u64::from(busy);
                stats.peak_busy_pct = Some(stats.peak_busy_pct.unwrap_or(busy).max(busy));
            }
        }
        // A failed probe breaks the interval. Never attribute the gap to
        // the preceding or following sample.
        self.previous = sample;
        if let Some(range) = remaining_us {
            stats.predict(elapsed, range);
        }
    }

    pub fn finish(&mut self, elapsed: Duration) {
        self.summary.elapsed_ms = elapsed.as_millis() as u64;
    }
}

impl Observations {
    fn predict(&mut self, elapsed: Duration, (low, high): (u64, u64)) {
        let finish = |us| (elapsed + Duration::from_micros(us)).as_millis() as u64;
        let next = Prediction {
            at_ms: elapsed.as_millis() as u64,
            earliest_finish_ms: finish(low),
            latest_finish_ms: finish(high),
        };
        self.predictions += 1;
        if let Some(previous) = self.last.as_ref().or(self.first.as_ref()) {
            let shift = previous.midpoint().abs_diff(next.midpoint());
            self.max_shift_ms = self.max_shift_ms.max(shift);
            self.total_shift_ms = self.total_shift_ms.saturating_add(shift);
            self.last = Some(next);
        } else {
            self.first = Some(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_worker_seconds_and_memory_do_not_depend_on_recorded_jobs() {
        let mut obs = Observations::default();
        let describe = |obs: &Observations| {
            obs.describe(
                Duration::from_millis(500),
                Duration::from_secs(8),
                3,
                Usage {
                    occupied: Duration::from_secs(12),
                    waiting: Duration::from_secs(4),
                    compiler: Duration::from_secs(3),
                },
            )
        };
        assert!(describe(&obs).contains("Memory     unavailable"));
        obs.ticks = 4;
        obs.load_samples = 3;
        obs.constrained_samples = 1;
        obs.min_available_pct = Some(8);
        let report = describe(&obs);
        assert!(report.contains("0.50s preparation, 8.00s checks"));
        assert!(report.contains("1.50 of 3 workers"));
        assert!(report.contains("12.00s combined, including 4.00s"));
        assert!(report.contains("3.00s for compilers"));
        assert!(report.contains("1/3 samples constrained, 8% minimum available, 1 unavailable"));
    }

    #[test]
    fn track_revisions_to_finish_time_independently_of_the_countdown() {
        let mut obs = Observations::default();
        obs.predict(Duration::from_secs(5), (11_000_000, 14_000_000));
        obs.predict(Duration::from_secs(10), (6_000_000, 9_000_000));
        assert_eq!(obs.total_shift_ms, 0);
        obs.predict(Duration::from_secs(15), (2_250_000, 5_250_000));
        obs.predict(Duration::from_secs(16), (1_000_000, 4_000_000));
        assert_eq!(obs.predictions, 4);
        assert_eq!(obs.max_shift_ms, 1250);
        assert_eq!(obs.total_shift_ms, 1500);
        assert_eq!(obs.first.unwrap().earliest_finish_ms, 16_000);
        assert_eq!(obs.last.unwrap().latest_finish_ms, 20_000);
    }
}
