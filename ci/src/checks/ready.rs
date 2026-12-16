//! Preserve dispatch priority within the work that fits. Predictions
//! only delay overlap. The first remaining job always makes progress.
use kio_ci_scheduler::Memory;
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

pub(super) struct Entry<'a, T> {
    pub id: &'a str,
    pub task: &'a T,
    pub early: bool,
    pub bytes: u64,
}

struct Pending<'a, T> {
    jobs: VecDeque<Entry<'a, T>>,
    reserved: u128,
    active: usize,
    capacity: Option<u64>,
    sampled: Instant,
    current: Option<Memory>,
}

pub(super) struct Ready<'a, T> {
    queue: Mutex<Pending<'a, T>>,
    changed: Condvar,
}

pub(super) struct Permit<'q, 'a, T> {
    queue: &'q Ready<'a, T>,
    bytes: u64,
}

impl<T> Drop for Permit<'_, '_, T> {
    fn drop(&mut self) {
        let mut q = self.queue.queue.lock().expect("ready queue poisoned");
        q.reserved -= u128::from(self.bytes);
        q.active -= 1;
        self.queue.changed.notify_all();
    }
}

impl<'a, T> Pending<'a, T> {
    fn refresh(&mut self, sample: Option<Memory>) {
        self.current = sample;
        if let Some(m) = sample {
            // The machine may have been busy at startup. Keep a high
            // watermark for projected overlap, bounded by live headroom
            // at dispatch and reset it when no work is active.
            let usable = m.available.saturating_sub(m.total / 10);
            self.capacity = Some(if self.active == 0 {
                usable
            } else {
                self.capacity.unwrap_or_default().max(usable).min(m.total)
            });
        }
    }

    fn select(&self) -> Option<usize> {
        if self.active == 0 {
            return Some(0);
        }
        let (Some(limit), Some(sample)) = (self.capacity, self.current) else {
            return Some(0);
        };
        // Active jobs may already contribute to the live reading. Check
        // the projection and live headroom independently, never subtract
        // outstanding reservations from currently free memory.
        let room = u128::from(limit).saturating_sub(self.reserved);
        // Unknown peaks can overlap while the host is healthy. Without
        // headroom even an unmeasured job has to wait for an active job
        // to finish or a fresh sample to show recovery.
        let headroom = sample.available.saturating_sub(sample.total / 10);
        if sample.constrained || room == 0 || headroom == 0 {
            return None;
        }
        let free = room.min(u128::from(headroom));
        let early = self.jobs.front()?.early;
        self.jobs
            .iter()
            .take_while(|job| job.early == early)
            .position(|job| u128::from(job.bytes) <= free)
    }
}

impl<'a, T> Ready<'a, T> {
    pub(super) fn new(jobs: impl Iterator<Item = Entry<'a, T>>) -> Self {
        let jobs: VecDeque<_> = jobs.collect();
        let current = (jobs.len() > 1).then(Memory::read).flatten();
        Self {
            queue: Mutex::new(Pending {
                jobs,
                reserved: 0,
                active: 0,
                capacity: current.map(|s| s.available.saturating_sub(s.total / 10)),
                sampled: Instant::now(),
                current,
            }),
            changed: Condvar::new(),
        }
    }

    pub(super) fn next(&self) -> Option<(&'a str, &'a T, Permit<'_, 'a, T>)> {
        self.next_with(Memory::read)
    }

    fn next_with(
        &self,
        sample: impl Fn() -> Option<Memory>,
    ) -> Option<(&'a str, &'a T, Permit<'_, 'a, T>)> {
        let mut queue = self.queue.lock().expect("ready queue poisoned");
        while !queue.jobs.is_empty() {
            if queue.capacity.is_some() && queue.sampled.elapsed() >= Duration::from_millis(250) {
                queue.refresh(sample());
                queue.sampled = Instant::now();
            }
            if let Some(index) = queue.select() {
                let Entry {
                    id, task, bytes, ..
                } = queue.jobs.remove(index).expect("selected ready job");
                queue.active += 1;
                queue.reserved += u128::from(bytes);
                return Some((id, task, Permit { queue: self, bytes }));
            }
            queue = self
                .changed
                .wait_timeout(queue, Duration::from_millis(250))
                .expect("ready queue poisoned")
                .0;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(id: &'static str, bytes: u64) -> Entry<'static, ()> {
        Entry {
            id,
            task: &(),
            early: false,
            bytes,
        }
    }

    #[test]
    fn pressure_also_protects_jobs_with_no_history() {
        let ready = Ready::new([job("cold", 0), job("other", 0)].into_iter());
        let mut q = ready.queue.lock().unwrap();
        let mut memory = Memory {
            total: 100,
            available: 40,
            constrained: true,
        };
        q.refresh(Some(memory));
        assert_eq!(q.select(), Some(0), "always let one job proceed");
        q.active = 1;
        q.jobs.pop_front();
        assert_eq!(q.select(), None, "a missing peak is not a free job");
        memory.constrained = false;
        q.refresh(Some(memory));
        assert_eq!(q.select(), Some(0), "recover on a healthy sample");
        q.reserved = 30;
        assert_eq!(q.select(), None, "no space left in the projection");
        q.refresh(None);
        assert_eq!(
            q.select(),
            Some(0),
            "fall back when the sensor is unavailable"
        );
    }

    #[test]
    fn low_headroom_at_start_does_not_stick_or_invert_priority() {
        let ready = Ready::new(
            [
                Entry {
                    early: true,
                    ..job("first", 2)
                },
                Entry {
                    early: true,
                    ..job("second", 3)
                },
                job("ordinary", 0),
            ]
            .into_iter(),
        );
        let mut pending = ready.queue.lock().unwrap();
        let mut memory = Memory {
            total: 10,
            available: 2,
            constrained: false,
        };
        pending.refresh(Some(memory));
        assert_eq!(pending.select(), Some(0));
        pending.active = 1;
        pending.reserved = u128::from(pending.jobs.pop_front().unwrap().bytes);
        assert_eq!(pending.select(), None);
        memory.available = 7;
        pending.refresh(Some(memory));
        assert_eq!(pending.select(), Some(0));
        memory.constrained = true;
        pending.refresh(Some(memory));
        assert_eq!(pending.select(), None);
        pending.refresh(None);
        assert_eq!(pending.select(), Some(0));
    }

    #[test]
    fn fill_a_gap_then_run_a_large_job_alone() {
        let ready = Ready::new([job("long", 6), job("heavy", 6), job("light", 1)].into_iter());
        let sample = || {
            Some(Memory {
                total: 10,
                available: 9,
                constrained: false,
            })
        };
        ready.queue.lock().unwrap().refresh(sample());
        let (first, _, a) = ready.next_with(sample).unwrap();
        let (second, _, b) = ready.next_with(sample).unwrap();
        assert_eq!((first, second), ("long", "light"));
        assert_eq!(ready.queue.lock().unwrap().select(), None);
        drop((a, b));
        ready.queue.lock().unwrap().capacity = Some(1);
        assert_eq!(ready.next().unwrap().0, "heavy");
        assert!(ready.next().is_none());
    }
}
