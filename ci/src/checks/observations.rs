//! Observations for comparing completed runs. Nothing here influences
//! dispatch, verdicts or admission. Keep the record bounded even on long runs.
use kio_ci_scheduler::LoadSample;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observations {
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
