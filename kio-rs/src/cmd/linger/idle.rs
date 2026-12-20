//! An idle interval starts when the final active request finishes.
use std::time::{Duration, Instant};

pub(super) struct Idle {
    timeout: Duration,
    active: usize,
    since: Instant,
}

impl Idle {
    pub(super) fn new(timeout: Duration, now: Instant) -> Self {
        Self {
            timeout,
            active: 0,
            since: now,
        }
    }

    pub(super) fn start(&mut self, override_seconds: u64) -> Duration {
        if override_seconds != 0 {
            self.timeout = Duration::from_secs(override_seconds);
        }
        self.active += 1;
        self.timeout
    }

    pub(super) fn finish(&mut self, now: Instant) {
        self.active = self
            .active
            .checked_sub(1)
            .expect("only active requests can finish");
        if self.active == 0 {
            self.since = now;
        }
    }

    pub(super) fn remaining(&self, now: Instant) -> Option<Duration> {
        (self.active == 0).then(|| self.timeout.saturating_sub(now.duration_since(self.since)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_finish_resets_inactivity() {
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut timer = Idle::new(Duration::from_secs(600), start);
        assert_eq!(timer.start(0), Duration::from_secs(600));
        assert_eq!(timer.start(5), Duration::from_secs(5));
        timer.finish(after(900));
        assert_eq!(timer.remaining(after(1000)), None);
        assert_eq!(timer.start(0), Duration::from_secs(5));
        timer.finish(after(1001));
        timer.finish(after(2000));
        assert_eq!(timer.remaining(after(2000)), Some(Duration::from_secs(5)));
        assert_eq!(timer.remaining(after(2004)), Some(Duration::from_secs(1)));
        assert_eq!(timer.remaining(after(2005)), Some(Duration::ZERO));
    }

    #[test]
    fn duration_does_not_need_to_fit_on_the_host_clock() {
        let now = Instant::now();
        let duration = Duration::from_secs(u64::MAX);
        let timer = Idle::new(duration, now);
        assert_eq!(timer.remaining(now), Some(duration));
    }
}
