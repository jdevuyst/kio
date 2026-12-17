//! Preserve dispatch priority within the work that fits. Predictions
//! only delay overlap. The first remaining job always makes progress.
use crate::corpus::Hints;
use kio_ci_scheduler::Memory;
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex},
    time::{Duration, Instant},
};

pub(super) struct Entry<'a, T> {
    pub id: &'a str,
    pub task: &'a T,
    pub hints: Hints,
    pub bytes: u64,
}

struct Pending<'a, T> {
    jobs: VecDeque<Entry<'a, T>>,
    reserved: u128,
    active: usize,
    capacity: Option<u64>,
    sampled: Instant,
    current: Option<Memory>,
    launched_high: bool,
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
        self.launched_high = false;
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
        // A high-memory hint carries no portable byte count. Until we
        // have a local peak, space these starts by one observation and
        // require the same recovery margin as the compiler queue.
        let defer_high = self.launched_high || sample.available < sample.total / 5;
        let long = self.jobs.front()?.hints.long;
        self.jobs
            .iter()
            .take_while(|job| job.hints.long == long)
            .position(|job| {
                if job.bytes > 0 {
                    u128::from(job.bytes) <= free
                } else {
                    !job.hints.high_memory || !defer_high
                }
            })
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
                launched_high: false,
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
                    id,
                    task,
                    bytes,
                    hints,
                } = queue.jobs.remove(index).expect("selected ready job");
                queue.launched_high |= hints.high_memory && bytes == 0;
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
            hints: Hints::default(),
            bytes,
        }
    }

    #[test]
    fn high_memory_hints_space_cold_starts_but_local_peaks_take_precedence() {
        let heavy = |id, bytes| Entry {
            hints: Hints {
                high_memory: true,
                long: false,
            },
            ..job(id, bytes)
        };
        let ready = Ready::new(
            [
                heavy("first", 0),
                heavy("second", 0),
                heavy("measured", 3),
                job("ordinary", 0),
            ]
            .into_iter(),
        );
        let healthy = || {
            Some(Memory {
                total: 100,
                available: 70,
                constrained: false,
            })
        };
        let mut q = ready.queue.lock().unwrap();
        q.refresh(healthy());
        drop(q);
        let (name, _, _running) = ready.next_with(healthy).unwrap();
        assert_eq!(name, "first");
        let mut q = ready.queue.lock().unwrap();
        assert_eq!(q.select(), Some(1), "the measured job fits");
        q.jobs.remove(1);
        assert_eq!(q.select(), Some(1), "fill a gap with light work");
        q.refresh(Some(Memory {
            available: 15,
            ..healthy().unwrap()
        }));
        assert_eq!(q.select(), Some(1), "wait for recovery");
        q.refresh(healthy());
        assert_eq!(q.select(), Some(0));
        q.refresh(None);
        assert_eq!(q.select(), Some(0));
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
                    hints: Hints {
                        long: true,
                        ..Hints::default()
                    },
                    ..job("first", 2)
                },
                Entry {
                    hints: Hints {
                        long: true,
                        ..Hints::default()
                    },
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
    fn loader_admission_uses_capacity_in_both_launch_orders() {
        use super::super::memory::loader_bytes;
        let small = || {
            Some(Memory {
                total: 4_905 << 20,
                available: 4_000 << 20,
                constrained: false,
            })
        };
        let haskell = || job("haskell", loader_bytes("haskell"));
        let js = || job("js", loader_bytes("js"));
        let other = || job("other", 0);
        let ready = Ready::new([haskell(), js(), other()].into_iter());
        ready.queue.lock().unwrap().refresh(small());
        let (id, _, permit) = ready.next_with(small).unwrap();
        assert_eq!(id, "haskell");
        {
            let mut pending = ready.queue.lock().unwrap();
            pending.refresh(small());
            assert_eq!(pending.select(), None, "still alone after a fresh reading");
        }
        drop(permit);
        assert_eq!(ready.next_with(small).unwrap().0, "js");

        let ready =
            Ready::new([other(), haskell(), js(), js(), job("light", 256 << 20)].into_iter());
        ready.queue.lock().unwrap().refresh(small());
        let (id, _, first) = ready.next_with(small).unwrap();
        assert_eq!(id, "other");
        let (id, _, second) = ready.next_with(small).unwrap();
        assert_eq!(id, "js");
        let mut pending = ready.queue.lock().unwrap();
        assert_eq!(pending.select(), Some(2), "only the light job fits");
        assert_eq!(pending.jobs.remove(2).unwrap().id, "light");
        assert_eq!(pending.select(), None);
        drop(pending);
        drop((first, second));
        assert_eq!(ready.next_with(small).unwrap().0, "haskell");

        let large = || {
            Some(Memory {
                total: 24 << 30,
                available: 20 << 30,
                constrained: false,
            })
        };
        let ready = Ready::new([haskell(), haskell(), js()].into_iter());
        ready.queue.lock().unwrap().refresh(large());
        let (_, _, _running) = ready.next_with(large).unwrap();
        assert_eq!(
            ready.queue.lock().unwrap().select(),
            Some(0),
            "two large jobs fit"
        );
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
