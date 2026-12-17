//! Best-effort aggregate feedback; all record access is under the claim-store lock.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

mod host;

// Give a newly admitted producer time to become visible before another increase.
const SAMPLE_MS: u64 = 1_000;
const GROW_MS: u64 = 2_000;
const STALE_MS: u64 = 10_000;
const RECORD_BYTES: u64 = 512;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sample {
    busy: u64,
    total: u64,
    available: u64,
    memory: u64,
    cpus: u64,
    pressure: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Feedback {
    after_idle: bool,
    target: usize,
    sampled_ms: u64,
    adjusted_ms: u64,
    sample: Sample,
}

impl Sample {
    fn memory_constrained(&self) -> bool {
        self.pressure || self.available <= self.memory / 10
    }
}

/// Use the same low watermark for phase settings and compiler admission.
/// An unavailable sample leaves the toolchain's ordinary settings intact.
pub fn memory_constrained() -> bool {
    host::memory_sample().is_some_and(|sample| sample.memory_constrained())
}

/// Memory visible to the scheduler. Keep this independent of CPU
/// accounting, which may be unavailable inside a constrained guest.
#[derive(Clone, Copy, Debug)]
pub struct Memory {
    pub total: u64,
    pub available: u64,
    pub constrained: bool,
}

impl Memory {
    /// Capacity class shared by Cargo admission and the compiler test profile.
    /// Use total memory so another build cannot change the decision mid-run.
    pub fn small_build_host(self) -> bool {
        self.total <= 8 * 1024 * 1024 * 1024
    }

    pub fn read() -> Option<Self> {
        let sample = host::memory_sample()?;
        Some(Self {
            total: sample.memory,
            available: sample.available,
            constrained: sample.memory_constrained(),
        })
    }
}

/// Read-only counters for local timing diagnostics. No claims or feedback
/// records are read or changed by taking a sample.
#[derive(Clone, Copy)]
pub struct LoadSample(Sample);

impl LoadSample {
    pub fn read() -> Option<Self> {
        host::sample().map(Self)
    }

    pub fn available_percent(self) -> u8 {
        (u128::from(self.0.available) * 100 / u128::from(self.0.memory)) as u8
    }

    pub fn constrained(self) -> bool {
        self.0.memory_constrained()
    }

    pub fn busy_percent_since(self, before: Self) -> Option<u8> {
        let (total, busy) = self.0.cpu_delta(before.0)?;
        Some((u128::from(busy) * 100 / u128::from(total)) as u8)
    }
}

impl Sample {
    fn cpu_delta(self, before: Self) -> Option<(u64, u64)> {
        let total = self.total.checked_sub(before.total)?;
        let busy = self.busy.checked_sub(before.busy)?;
        (self.cpus == before.cpus && total > 0 && busy <= total).then_some((total, busy))
    }
}

impl Feedback {
    fn initial(now: u64, sample: Sample) -> Self {
        Self {
            after_idle: false,
            target: 1,
            sampled_ms: now,
            adjusted_ms: now,
            sample,
        }
    }

    fn advance(self, now: u64, sample: Sample, ceiling: usize, backlog: bool) -> Self {
        let mut next = Self {
            sampled_ms: now,
            sample,
            target: self.target.min(ceiling).max(1),
            ..self
        };
        let Some(elapsed) = now
            .checked_sub(self.sampled_ms)
            .filter(|ms| *ms <= STALE_MS)
        else {
            return Self::initial(now, sample);
        };
        let comparable = sample.memory > 0
            && sample.available <= sample.memory
            && sample.memory == self.sample.memory;
        let Some((total, busy)) = sample.cpu_delta(self.sample) else {
            return Self::initial(now, sample);
        };
        if !comparable || elapsed < SAMPLE_MS {
            return Self::initial(now, sample);
        }
        // Sustained spare capacity can accommodate one new producer per
        // observation. Keep the slower cadence if memory is falling rapidly
        // or a recent pressure signal has only just cleared.
        let spare = busy <= total / 2
            && !self.sample.memory_constrained()
            && sample.available.min(self.sample.available) >= sample.memory / 5 * 2
            && self.sample.available.saturating_sub(sample.available) <= sample.memory / 20;
        let growth_interval = if spare { SAMPLE_MS } else { GROW_MS };
        // Distinct watermarks avoid oscillation at a single memory threshold.
        if sample.memory_constrained() {
            next.target = 1;
            next.adjusted_ms = now;
        } else if backlog
            && sample.available >= sample.memory / 5
            && u128::from(busy) * 5 <= u128::from(total) * 4
            && now
                .checked_sub(self.adjusted_ms)
                .is_some_and(|ms| ms >= growth_interval)
        {
            next.target = next.target.saturating_add(1).min(ceiling).max(1);
            next.adjusted_ms = now;
        }
        next
    }

    fn read(path: &Path) -> Option<Self> {
        if !fs::symlink_metadata(path).ok()?.file_type().is_file() {
            return None;
        }
        let mut bytes = String::new();
        File::open(path)
            .ok()?
            .take(RECORD_BYTES + 1)
            .read_to_string(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > RECORD_BYTES {
            return None;
        }
        let idle_record = bytes.strip_prefix("idle ");
        let fields: Vec<u64> = idle_record
            .unwrap_or(&bytes)
            .split_ascii_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        let [
            1,
            target,
            sampled_ms,
            adjusted_ms,
            busy,
            total,
            available,
            memory,
            cpus,
            pressure,
        ] = fields[..]
        else {
            return None;
        };
        let unavailable = target == 1
            && busy == 0
            && total == 0
            && available == 0
            && memory == 0
            && cpus == 0
            && pressure == 0;
        if target == 0
            || (target != 1 && adjusted_ms > sampled_ms)
            || pressure > 1
            || busy > total
            || available > memory
            || (!unavailable && (cpus == 0 || memory == 0))
        {
            return None;
        }
        Some(Self {
            after_idle: idle_record.is_some(),
            target: usize::try_from(target).ok()?,
            sampled_ms,
            adjusted_ms,
            sample: Sample {
                busy,
                total,
                available,
                memory,
                cpus,
                pressure: pressure != 0,
            },
        })
    }

    fn write(self, path: &Path) -> std::io::Result<()> {
        if let Ok(metadata) = fs::symlink_metadata(path)
            && !metadata.file_type().is_file()
        {
            return Err(std::io::Error::other(
                "feedback record is not a regular file",
            ));
        }
        // A partial write is a reset, never durable learned capacity. No fsync is needed.
        writeln!(
            File::create(path)?,
            "{}1 {} {} {} {} {} {} {} {} {}",
            if self.after_idle { "idle " } else { "" },
            self.target,
            self.sampled_ms,
            self.adjusted_ms,
            self.sample.busy,
            self.sample.total,
            self.sample.available,
            self.sample.memory,
            self.sample.cpus,
            u8::from(self.sample.pressure)
        )
    }
}

pub(super) fn target(path: &Path, ceiling: usize, idle: bool, backlog: bool) -> usize {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|time| u64::try_from(time.as_millis()).ok());
    target_with(path, ceiling, idle, backlog, now, host::sample)
}

fn target_with(
    path: &Path,
    ceiling: usize,
    idle: bool,
    backlog: bool,
    now: Option<u64>,
    probe: impl FnOnce() -> Option<Sample>,
) -> usize {
    let Some(now) = now else {
        let _ = fs::remove_file(path);
        return 1;
    };
    let old = Feedback::read(path)
        .filter(|old| old.sampled_ms <= now && old.adjusted_ms <= now)
        .map(|mut old| {
            if idle || old.after_idle {
                let fresh = now - old.sampled_ms < SAMPLE_MS;
                let headroom =
                    !old.sample.pressure && old.sample.available >= old.sample.memory / 5;
                let same_ceiling = u64::try_from(ceiling).ok() == Some(old.sample.cpus);
                if !fresh || !headroom || !same_ceiling || old.target == 1 {
                    old.adjusted_ms = now;
                    old.target = 1;
                }
                old.after_idle = idle && old.target > 1;
            }
            old
        });
    if idle {
        // A lone request needs one slot. New demand can use the last native
        // observation only until its original sampling interval ends.
        let _ = old
            .unwrap_or_else(|| Feedback::initial(now, Sample::default()))
            .write(path);
        return 1;
    }
    if let Some(old) = old
        && now
            .checked_sub(old.sampled_ms)
            .is_some_and(|ms| ms < SAMPLE_MS)
    {
        if old.write(path).is_err() {
            return 1;
        }
        return old.target.min(ceiling).max(1);
    }
    // Persist the unavailable result before probing, so failures share the cadence
    // and an unwritable record cannot retain a high target or trigger repeated probes.
    if Feedback::initial(now, Sample::default())
        .write(path)
        .is_err()
    {
        return 1;
    }
    let Some(sample) = probe() else {
        return 1;
    };
    let next = old.map_or_else(
        || Feedback::initial(now, sample),
        |old| old.advance(now, sample, ceiling, backlog),
    );
    if next.write(path).is_err() {
        return 1;
    }
    next.target
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(label: &str) -> std::path::PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "kio-feedback-{label}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn sample(second: u64) -> Sample {
        Sample {
            busy: second * 100,
            total: second * 800,
            available: 80,
            memory: 100,
            cpus: 8,
            pressure: false,
        }
    }

    #[test]
    fn load_observations_need_comparable_counters() {
        let first = LoadSample(sample(1));
        let last = LoadSample(sample(3));
        assert_eq!(last.busy_percent_since(first), Some(12));
        assert_eq!(last.available_percent(), 80);
        assert!(!last.constrained());
        assert_eq!(last.busy_percent_since(last), None);
        assert_eq!(first.busy_percent_since(last), None);
        for invalid in [
            Sample { cpus: 4, ..last.0 },
            Sample {
                busy: 1900,
                ..last.0
            },
        ] {
            assert_eq!(LoadSample(invalid).busy_percent_since(first), None);
        }
    }

    #[test]
    fn cold_compiler_growth_respects_cpu_and_memory_independently() {
        for (cpus, available, target) in [(2, 5, 1), (2, 80, 2), (16, 5, 1), (16, 80, 9)] {
            let read = |t| Sample {
                cpus,
                available,
                ..sample(t)
            };
            let mut state = Feedback::initial(0, read(0));
            assert_eq!(state.target, 1);
            for t in 1..=8 {
                state = state.advance(t * 1000, read(t), cpus as usize, true);
            }
            assert_eq!(state.target, target);
        }
    }

    #[test]
    fn use_spare_capacity_only_with_stable_headroom_and_demand() {
        let first = Feedback::initial(0, sample(0));
        let healthy = sample(1);
        let target = |s| first.advance(1000, s, 8, true).target;
        assert_eq!(target(healthy), 2);
        assert_eq!(
            target(Sample {
                busy: 500,
                ..healthy
            }),
            1
        );
        assert_eq!(
            target(Sample {
                available: 60,
                ..healthy
            }),
            1
        );
        assert_eq!(
            target(Sample {
                pressure: true,
                ..healthy
            }),
            1
        );
        assert_eq!(first.advance(1000, healthy, 8, false).target, 1);
        assert_eq!(first.advance(1000, healthy, 1, true).target, 1);
        let tight = Feedback::initial(
            0,
            Sample {
                available: 30,
                ..sample(0)
            },
        );
        assert_eq!(
            tight
                .advance(
                    1000,
                    Sample {
                        available: 30,
                        ..healthy
                    },
                    8,
                    true
                )
                .target,
            1
        );
        assert_eq!(
            tight
                .advance(
                    2000,
                    Sample {
                        available: 30,
                        ..sample(2)
                    },
                    8,
                    true
                )
                .target,
            2
        );
    }

    #[test]
    fn low_memory_uses_pressure_or_the_inclusive_low_watermark() {
        let mut sample = Sample {
            memory: 100,
            available: 11,
            ..Default::default()
        };
        assert!(!sample.memory_constrained());
        sample.pressure = true;
        assert!(sample.memory_constrained());
        sample.pressure = false;
        sample.available = 10;
        assert!(sample.memory_constrained());
    }

    #[test]
    fn sustained_backlog_grows_and_pressure_only_lowers_future_target() {
        let mut state = Feedback::initial(0, sample(0));
        for second in 1..=6 {
            state = state.advance(second * 1000, sample(second), 8, true);
        }
        assert_eq!(state.target, 7);
        let pressured = Sample {
            pressure: true,
            ..sample(7)
        };
        state = state.advance(7000, pressured, 8, true);
        assert_eq!(state.target, 1);
        state = state.advance(
            8000,
            Sample {
                available: 5,
                ..sample(8)
            },
            8,
            true,
        );
        assert_eq!(state.target, 1);
    }

    #[test]
    fn pressure_resets_high_target_and_preserves_shared_recovery_cadence() {
        for (label, pressure, available) in [("pressure", true, 80), ("low-memory", false, 10)] {
            let root = root(label);
            let path = root.join("feedback");
            Feedback {
                target: 8,
                ..Feedback::initial(14_000, sample(14))
            }
            .write(&path)
            .unwrap();

            assert_eq!(
                target_with(&path, 8, false, true, Some(15_000), || Some(Sample {
                    pressure,
                    available,
                    ..sample(15)
                })),
                1,
                "{label} must stop additional admission even when the prior target was high"
            );
            assert_eq!(
                target_with(&path, 8, false, true, Some(15_001), || panic!(
                    "successive heads share the pressure sample"
                )),
                1
            );
            for (second, available, expected) in [
                (16, 80, 1),
                (17, 15, 1),
                (18, 80, 2),
                (19, 80, 3),
                (20, 80, 4),
            ] {
                assert_eq!(
                    target_with(&path, 8, false, true, Some(second * 1000), || Some(
                        Sample {
                            available,
                            ..sample(second)
                        }
                    )),
                    expected,
                    "{label} recovery at second {second}"
                );
            }
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn no_backlog_busy_cpu_and_low_memory_do_not_grow() {
        for (backlog, available, busy) in [(false, 80, 100), (true, 80, 790), (true, 15, 100)] {
            let mut state = Feedback::initial(0, sample(0));
            for second in 1..=10 {
                state = state.advance(
                    second * 1000,
                    Sample {
                        available,
                        busy: second * busy,
                        ..sample(second)
                    },
                    8,
                    backlog,
                );
            }
            assert_eq!(state.target, 1);
        }
    }

    #[test]
    fn ceilings_bad_clocks_and_incomparable_counters_reset_or_clamp() {
        let state = Feedback {
            target: 5,
            ..Feedback::initial(5000, sample(5))
        };
        assert_eq!(state.advance(6000, sample(6), 1, true).target, 1);
        for (now, input) in [
            (4000, sample(6)),
            (16000, sample(16)),
            (6000, sample(0)),
            (
                6000,
                Sample {
                    cpus: 4,
                    ..sample(6)
                },
            ),
            (
                6000,
                Sample {
                    available: 101,
                    ..sample(6)
                },
            ),
        ] {
            assert_eq!(state.advance(now, input, 8, true).target, 1);
        }
    }

    #[test]
    fn short_idle_gap_uses_only_the_unexpired_healthy_observation() {
        let root = root("brief-idle");
        let path = root.join("feedback");
        for (resumption, available, pressure, ceiling, expected) in [
            (6999, 80, false, 8, 4),
            (6999, 80, false, 2, 1),
            (7000, 80, false, 8, 1),
            (7001, 80, false, 8, 1),
            (6999, 15, false, 8, 1),
            (6999, 80, true, 8, 1),
        ] {
            Feedback {
                target: 4,
                ..Feedback::initial(
                    6000,
                    Sample {
                        available,
                        pressure,
                        ..sample(6)
                    },
                )
            }
            .write(&path)
            .unwrap();
            for at in [6100, 6800] {
                assert_eq!(
                    target_with(&path, 8, true, false, Some(at), || panic!(
                        "lone request probed"
                    )),
                    1
                );
            }
            assert_eq!(
                target_with(&path, ceiling, false, true, Some(resumption), || Some(
                    sample(7)
                )),
                expected
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn truncated_idle_record_cannot_restore_an_active_high_target() {
        let root = root("torn-idle");
        let path = root.join("feedback");
        Feedback {
            after_idle: true,
            target: 4,
            ..Feedback::initial(6000, sample(6))
        }
        .write(&path)
        .unwrap();
        let bytes = fs::read(&path).unwrap();
        for end in 0..=bytes.len() {
            fs::write(&path, &bytes[..end]).unwrap();
            assert!(Feedback::read(&path).is_none_or(|record| record.after_idle));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_record_throttles_successive_heads_and_rejects_torn_state() {
        let root = root("record");
        let path = root.join("feedback");
        Feedback::initial(0, sample(0)).write(&path).unwrap();
        assert_eq!(
            target_with(&path, 8, true, true, Some(0), || panic!(
                "cold lone request does not probe"
            )),
            1
        );
        for second in 1..=6 {
            assert_eq!(
                target_with(&path, 8, false, true, Some(second * 1000), || Some(sample(
                    second
                ))),
                1 + second as usize
            );
            assert_eq!(
                target_with(&path, 8, false, true, Some(second * 1000), || panic!(
                    "a second head must not sample again"
                )),
                1 + second as usize
            );
        }
        assert_eq!(
            target_with(&path, 1, false, true, Some(6001), || panic!(
                "ceiling clamps without probing"
            )),
            1
        );
        assert_eq!(
            target_with(&path, 8, true, true, Some(6001), || panic!(
                "lone request preserves sample cadence"
            )),
            1
        );
        assert_eq!(
            target_with(&path, 8, false, true, Some(6002), || panic!(
                "renewed demand can use the existing observation"
            )),
            7
        );
        assert_eq!(Feedback::read(&path).unwrap().adjusted_ms, 6000);
        for bytes in [
            "1 8",
            "idle ",
            "idle 1 4 6000 6000 10 100 80 100 8",
            "2 8 0 0 0 0 0 1 1 0",
            "1 0 0 0 0 0 0 1 1 0",
            "1 4 0 1 0 0 80 100 8 0",
        ] {
            fs::write(&path, bytes).unwrap();
            assert_eq!(
                target_with(&path, 8, false, true, Some(7000), || Some(sample(7))),
                1
            );
        }
        fs::write(&path, "8 ".repeat(1000)).unwrap();
        assert!(Feedback::read(&path).is_none());
        assert_eq!(target_with(&path, 8, false, true, Some(8000), || None), 1);
        assert_eq!(Feedback::read(&path).unwrap().target, 1);
        assert_eq!(
            target_with(&path, 8, false, true, Some(8001), || panic!(
                "unavailable samples are throttled"
            )),
            1
        );
        assert_eq!(
            target_with(&root, 8, false, true, Some(9000), || panic!(
                "unwritable state is checked before probing"
            )),
            1
        );
        let cold = root.join("cold");
        assert_eq!(
            target_with(&cold, 8, true, false, Some(0), || panic!(
                "an idle first command needs no sample"
            )),
            1
        );
        assert_eq!(
            target_with(&cold, 8, false, true, Some(1), || panic!(
                "cold unavailable state is throttled"
            )),
            1
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unwritable_record_rejects_even_a_fresh_high_target() {
        #[cfg(unix)]
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let root = root("readonly");
        let path = root.join("feedback");
        Feedback {
            target: 4,
            ..Feedback::initial(0, sample(0))
        }
        .write(&path)
        .unwrap();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut readonly = original.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly).unwrap();
        let target = target_with(&path, 8, false, true, Some(1), || {
            panic!("fresh state does not need a probe")
        });
        fs::set_permissions(&path, original).unwrap();
        assert_eq!(target, 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn existing_store_lock_serializes_one_feedback_step_and_preserves_holders() {
        use crate::resource_admission::{ClaimKind, ClaimStore, SchedulerResource, StoreDecision};
        use std::num::NonZeroUsize;
        let root = root("store");
        let store = ClaimStore::open(root.clone(), SchedulerResource::Compiler).unwrap();
        let path = store.compiler_feedback_path();
        Feedback::initial(0, sample(0)).write(&path).unwrap();
        let (holder, _) = store
            .create_pending(
                NonZeroUsize::new(8).unwrap(),
                ClaimKind::Adaptive,
                |_, _| StoreDecision::Admit,
            )
            .unwrap();
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let store = store.clone();
                let path = path.clone();
                std::thread::spawn(move || {
                    store
                        .create_pending(
                            NonZeroUsize::new(8).unwrap(),
                            ClaimKind::Adaptive,
                            |_, _| {
                                assert_eq!(
                                    target_with(&path, 8, false, true, Some(2000), || Some(
                                        sample(2)
                                    )),
                                    2
                                );
                                StoreDecision::Wait
                            },
                        )
                        .unwrap()
                        .0
                })
            })
            .collect();
        let waiters: Vec<_> = handles
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(Feedback::read(&path).unwrap().target, 2);
        store
            .reconsider(&waiters[0], |snapshot, _| {
                assert_eq!(snapshot.active_total(), 1);
                assert_eq!(
                    target_with(&path, 8, false, true, Some(3000), || Some(Sample {
                        pressure: true,
                        ..sample(3)
                    })),
                    1
                );
                assert_eq!(snapshot.active_total(), 1);
                StoreDecision::Wait
            })
            .unwrap();
        drop((holder, waiters));
        fs::remove_dir_all(root).unwrap();
    }
}
