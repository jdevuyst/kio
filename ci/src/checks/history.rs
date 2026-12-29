//! Completed observations inform dispatch and live estimates only.
//! No cache hit or verdict can come from here.
use super::{
    Task,
    observations::{Observations, Resources},
};
use crate::scratch;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

// Each check can contribute both a service time and a resource record.
// Allow 32,768 such pairs at full integer widths while bounding each read.
const LIMIT: u64 = 8 * 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(30 * 86400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Broad,
    Focused,
}

type Timings = BTreeMap<u64, u64>;

const FORMAT: &str = "kio-ci-service-v2";

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    format: String,
    file: String,
    us: Timings,
    observations: Observations,
}

struct Store(PathBuf);
struct Record {
    timestamp: Duration,
    scope: Scope,
    path: PathBuf,
}

impl Record {
    fn from_file(path: PathBuf) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let (time, rest) = name.strip_suffix(".json")?.split_once('-')?;
        let (pid, scope) = rest.split_once('-')?;
        if time.len() != 20
            || !time.bytes().all(|b| b.is_ascii_digit())
            || pid.parse::<u32>().is_err()
        {
            return None;
        }
        let scope = match scope {
            "broad" => Scope::Broad,
            "focused" => Scope::Focused,
            _ => return None,
        };
        Some(Self {
            timestamp: Duration::from_nanos(time.parse().ok()?),
            scope,
            path,
        })
    }

    fn load(&self) -> Option<(Timings, Observations)> {
        let meta = self.path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > LIMIT {
            return None;
        }
        let mut bytes = Vec::new();
        File::open(&self.path)
            .ok()?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > LIMIT {
            return None;
        }
        let sample: Sample = serde_json::from_slice(&bytes).ok()?;
        if sample.format != FORMAT || sample.file != self.path.file_name()?.to_str()? {
            return None;
        }
        Some((sample.us, sample.observations))
    }
}

impl Store {
    fn visit(
        &self,
        now: Duration,
        prune: bool,
        mut visit: impl FnMut(Timings, Observations),
    ) -> io::Result<()> {
        let mut records = fs::read_dir(&self.0)?
            .filter_map(|item| Record::from_file(item.ok()?.path()))
            .collect::<Vec<_>>();
        records.sort_unstable_by(|a, b| {
            b.timestamp
                .cmp(&a.timestamp)
                .then_with(|| b.path.cmp(&a.path))
        });
        let (mut broad, mut focused) = (10, 20);
        // Bound work even after failed cleanup. Partial writes and files
        // in another format never count toward either quota.
        for record in records.into_iter().take(96) {
            let Some(age) = now.checked_sub(record.timestamp) else {
                continue;
            };
            let left = match record.scope {
                Scope::Broad => &mut broad,
                Scope::Focused => &mut focused,
            };
            let expired = age > LIFETIME || *left == 0;
            if expired && !prune {
                continue;
            }
            let Some(data) = record.load() else { continue };
            if expired {
                // Published names are immutable. Two collectors can retire
                // the same completed file without touching any writer.
                if let Err(e) = fs::remove_file(&record.path)
                    && e.kind() != io::ErrorKind::NotFound
                {
                    return Err(e);
                }
            } else {
                *left -= 1;
                visit(data.0, data.1);
            }
        }
        Ok(())
    }

    fn publish(
        &self,
        now: Duration,
        scope: Scope,
        times: Timings,
        observations: Observations,
    ) -> io::Result<()> {
        let kind = match scope {
            Scope::Broad => "broad",
            Scope::Focused => "focused",
        };
        let name = format!("{:020}-{}-{kind}.json", now.as_nanos(), std::process::id());
        let path = self.0.join(&name);
        let tmp = path.with_extension("tmp");
        let data = serde_json::to_vec(&Sample {
            format: FORMAT.into(),
            file: name,
            us: times,
            observations,
        })?;
        if data.len() as u64 > LIMIT {
            return Err(io::Error::other("run too large for scheduling history"));
        }
        let mut file = File::create_new(&tmp)?;
        // Linking the fully written file never replaces another result.
        let write = file.write_all(&data);
        drop(file);
        let publish = write.and_then(|()| fs::hard_link(&tmp, &path));
        let cleanup = fs::remove_file(&tmp);
        publish.and(cleanup)?;
        self.visit(now, true, |_, _| {})
    }
}

fn clock() -> io::Result<Duration> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(io::Error::other)
}

// Only the worker that performs shared setup should get dispatch credit.
// Every worker it occupies needs a time estimate, even if it only waited.
#[derive(Default)]
struct Samples {
    service: Vec<u64>,
    occupied: Vec<u64>,
}

pub(super) struct Forecast<'a> {
    pub workers: usize,
    // Minimum, lower median and maximum worker time in microseconds.
    pub times: BTreeMap<&'a str, [u64; 3]>,
}

#[derive(Default)]
struct Peaks {
    largest: u64,
    runs: usize,
}

pub(super) struct History<'a> {
    jobs: BTreeMap<u64, Resources>,
    pub forecast: Forecast<'a>,
    root: &'a Path,
    scope: Scope,
    keys: BTreeMap<&'a str, u64>,
    predicted: BTreeMap<&'a str, u64>,
    peaks: BTreeMap<u64, Peaks>,
    measured: Timings,
}

impl<'a> History<'a> {
    pub(super) fn open<'r>(
        root: &'a Path,
        scope: Scope,
        plan: &'a BTreeMap<String, Task>,
        runs: impl IntoIterator<Item = &'r super::cases::Run>,
        workers: usize,
        compiler_jobs: Option<std::num::NonZeroUsize>,
        memory: super::memory::Policy,
    ) -> Result<Self, String> {
        let store = Store(scratch::machine_directory(root, "scheduling")?);
        let mut environment = DefaultHasher::new();
        (
            std::env::consts::OS,
            std::env::consts::ARCH,
            workers,
            std::env::var_os("KIO_CI_SCHEDULE_COMPILER_JOBS"),
            compiler_jobs,
            std::env::var_os("CARGO_BUILD_JOBS"),
            std::env::var_os("KIO_CI_SERIALIZE_CARGO"),
            std::env::var_os("KIO_TEST_RUNNER_CACHE_DISABLE"),
            kio_ci_scheduler::Memory::read().map(|m| m.total),
            memory,
        )
            .hash(&mut environment);
        for run in runs {
            run.hash_tools(&mut environment)
        }
        let keys = plan
            .iter()
            .map(|(id, task)| {
                // These hashes are disposable matching hints, never evidence
                // that an input, artifact or tool can be reused.
                let mut key = environment.clone();
                match task {
                    Task::Repository(super::Operation::FormatComments(batch)) => {
                        (id, batch.count).hash(&mut key)
                    }
                    Task::Repository(super::Operation::CompilerTests(build)) => {
                        (id, build).hash(&mut key)
                    }
                    Task::Repository(_) => id.hash(&mut key),
                    // Earlier case timings omitted embedded script execution.
                    Task::Case(job) => {
                        ("case-service-v2", job.case_name(id), job.description()).hash(&mut key)
                    }
                }
                (id.as_str(), key.finish())
            })
            .collect::<BTreeMap<_, _>>();
        // Multiple jobs can share a key. Each completed run contributes
        // at most one sample per key to each distribution.
        let mut observations = keys
            .values()
            .map(|&key| (key, Samples::default()))
            .collect::<BTreeMap<_, _>>();
        let now = clock().map_err(|e| e.to_string())?;
        let mut peaks = BTreeMap::<u64, Peaks>::new();
        store
            .visit(now, false, |times, run| {
                for (key, time) in times {
                    if let Some(samples) = observations.get_mut(&key)
                        && time != 0
                    {
                        samples.service.push(time);
                    }
                }
                for (key, job) in run.jobs {
                    let Some(samples) = observations.get_mut(&key) else {
                        continue;
                    };
                    if job.occupied_us != 0 {
                        samples.occupied.push(job.occupied_us);
                    }
                    // A cache hit or a missed peak cannot erase a larger
                    // recent observation.
                    if job.samples > 0
                        && let Some(bytes @ 1..) = job.peak_bytes
                    {
                        let peak = peaks.entry(key).or_default();
                        peak.largest = peak.largest.max(bytes);
                        peak.runs += 1;
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        for samples in observations.values_mut() {
            samples.service.sort_unstable();
            samples.occupied.sort_unstable();
        }
        let mut predicted = BTreeMap::new();
        let mut forecast = Forecast {
            workers,
            times: BTreeMap::new(),
        };
        for (&id, key) in &keys {
            let samples = &observations[key];
            if !samples.service.is_empty() {
                predicted.insert(id, samples.service[(samples.service.len() - 1) / 2]);
            }
            let times = &samples.occupied;
            if times.len() >= 3 {
                forecast.times.insert(
                    id,
                    [
                        times[0],
                        times[(times.len() - 1) / 2],
                        times[times.len() - 1],
                    ],
                );
            }
        }
        Ok(Self {
            root,
            scope,
            keys,
            predicted,
            peaks,
            forecast,
            jobs: BTreeMap::new(),
            measured: Timings::new(),
        })
    }

    pub(super) fn reservation(&self, id: &str, initial: u64) -> u64 {
        // A single observation may be a cache hit. Raise the estimate
        // immediately but require a repeat before lowering it.
        match self.peaks.get(&self.keys[id]) {
            None => initial,
            Some(p) if p.runs < 2 => initial.max(p.largest),
            Some(p) => p.largest,
        }
    }

    pub(super) fn predictions(&self) -> &BTreeMap<&'a str, u64> {
        &self.predicted
    }

    pub(super) fn observe(&mut self, id: &str, resources: super::observations::Resources) {
        let entry = self.jobs.entry(self.keys[id]).or_default();
        entry.occupied_us = entry.occupied_us.max(resources.occupied_us);
        entry.peak_bytes = entry.peak_bytes.max(resources.peak_bytes);
        entry.samples = entry.samples.saturating_add(resources.samples);
        entry.queue_us = entry.queue_us.saturating_add(resources.queue_us);
    }

    pub(super) fn record(&mut self, id: &str, duration: Duration) {
        self.measured
            .insert(self.keys[id], duration.as_micros().max(1) as u64);
    }

    pub(super) fn save(self, mut summary: Observations) -> Result<(), String> {
        summary.jobs = self.jobs;
        let store = Store(scratch::machine_directory(self.root, "scheduling")?);
        let now = clock().map_err(|e| e.to_string())?;
        store
            .publish(now, self.scope, self.measured, summary)
            .map_err(|e| e.to_string())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Fixture(Store);
    impl Fixture {
        fn new() -> Self {
            static ID: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "kio-ci-history-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(Store(path))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0.0).unwrap()
        }
    }

    #[test]
    fn broad_run_keeps_service_times_and_resources_for_the_whole_matrix() {
        let fixture = Fixture::new();
        let store = &fixture.0;
        let now = Duration::from_secs(1);
        let jobs = 32_768;
        let mut times = Timings::new();
        let mut summary = Observations::default();
        for offset in 0..jobs {
            let key = u64::MAX - offset;
            times.insert(key, 3_000_000 + offset);
            summary.jobs.insert(
                key,
                Resources {
                    occupied_us: 4_000_000 + offset,
                    queue_us: 1_000_000,
                    peak_bytes: Some(1 << 30),
                    samples: 4,
                },
            );
        }
        store.publish(now, Scope::Broad, times, summary).unwrap();
        let mut loaded = 0;
        store
            .visit(now, false, |times, summary| {
                assert_eq!(times.len(), jobs as usize);
                assert_eq!(summary.jobs.len(), times.len());
                for (key, time) in times {
                    let job = summary.jobs[&key];
                    assert_eq!(time, 3_000_000 + (u64::MAX - key));
                    assert_eq!(job.occupied_us, time + job.queue_us);
                    assert_eq!(job.peak_bytes, Some(1 << 30));
                    assert_eq!(job.samples, 4);
                }
                loaded += 1;
            })
            .unwrap();
        assert_eq!(loaded, 1);
    }

    #[test]
    fn history_size_limit_includes_the_last_byte_and_protects_larger_files() {
        let fixture = Fixture::new();
        let store = &fixture.0;
        let now = Duration::from_secs(1);
        store
            .publish(
                now,
                Scope::Broad,
                Timings::from([(7, 23)]),
                Observations::default(),
            )
            .unwrap();
        let path = store.0.read_dir().unwrap().next().unwrap().unwrap().path();
        let mut bytes = fs::read(&path).unwrap();
        bytes.resize(LIMIT as usize, b' ');
        fs::write(&path, &bytes).unwrap();
        let mut seen = Vec::new();
        store
            .visit(now, false, |times, _| seen.extend(times))
            .unwrap();
        assert_eq!(seen, [(7, 23)]);

        // Trailing spaces keep the same record valid JSON on both sides of the limit.
        bytes.push(b' ');
        fs::write(&path, &bytes).unwrap();
        store.visit(now, false, |_, _| panic!("oversized")).unwrap();
        let stale = now + LIFETIME + Duration::from_secs(1);
        store.visit(stale, true, |_, _| panic!("expired")).unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn only_retire_owned_complete_runs_with_separate_quotas() {
        let fixture = Fixture::new();
        let store = &fixture.0;
        for i in 1..=34 {
            store
                .publish(
                    Duration::from_secs(i),
                    if i <= 12 {
                        Scope::Broad
                    } else {
                        Scope::Focused
                    },
                    Timings::from([(i, 25)]),
                    Observations::default(),
                )
                .unwrap();
        }
        let mut seen = Vec::new();
        let time = Duration::from_secs(34);
        store
            .visit(time, false, |times, _| seen.extend(times.into_keys()))
            .unwrap();
        let wanted = (3..=12).chain(15..=34).rev().collect::<Vec<_>>();
        assert_eq!(seen, wanted);
        assert_eq!(store.0.read_dir().unwrap().count(), 30);
        let sample = store.0.read_dir().unwrap().next().unwrap().unwrap().path();
        let other = store.0.join("00000000000000000004-3-broad.json");
        fs::copy(&sample, &other).unwrap();
        let bad = store.0.join("00000000000000000005-3-broad.json");
        fs::write(&bad, "not JSON").unwrap();
        let future = store.0.join("00000000000000000006-3-broad.json");
        fs::write(&future, r#"{"format":"other"}"#).unwrap();
        let pending = bad.with_extension("tmp");
        fs::write(&pending, "unfinished").unwrap();
        let note = store.0.join("notes.md");
        fs::write(&note, "preserve").unwrap();
        #[cfg(unix)]
        let link = store.0.join("00000000000000000008-3-broad.json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&bad, &link).unwrap();
        let stale = time + LIFETIME + Duration::from_secs(1);
        store.visit(stale, false, |_, _| panic!("expired")).unwrap();
        assert!(sample.exists());
        store.visit(stale, true, |_, _| panic!("expired")).unwrap();
        assert!(!sample.exists());
        for file in [other, bad, future, pending, note] {
            assert!(file.exists())
        }
        #[cfg(unix)]
        assert!(link.is_symlink());
    }

    #[test]
    fn ignore_and_preserve_records_outside_the_current_format() {
        let fixture = Fixture::new();
        let store = &fixture.0;
        let now = Duration::from_secs(10);
        let name = "00000000001000000000-1-broad.json";
        let path = store.0.join(name);
        let sample = serde_json::json!({
            "format": FORMAT, "file": name, "us": {"7": 23},
            "observations": Observations::default()
        });
        let mut old = sample.clone();
        old["format"] = "kio-ci-service-v1".into();
        let mut missing = old.clone();
        missing.as_object_mut().unwrap().remove("observations");
        let mut unknown_field = sample.clone();
        unknown_field["future"] = true.into();
        let mut unknown_observation = sample;
        unknown_observation["observations"]["future"] = true.into();
        for data in [old, missing, unknown_field, unknown_observation] {
            let original = data.to_string();
            fs::write(&path, &original).unwrap();
            for time in [now, now + LIFETIME] {
                store
                    .visit(time, true, |_, _| panic!("accepted {original}"))
                    .unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), original);
            }
        }
    }

    #[test]
    fn dispatch_uses_completed_observations_with_matching_capacity() {
        let fixture = Fixture::new();
        let root = &fixture.0.0;
        let plan = super::super::CHECKS
            .iter()
            .take(4)
            .map(|check| {
                (
                    check.id.to_string(),
                    check.plan(&mut Default::default()).unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let open = |workers| {
            History::open(
                root,
                Scope::Focused,
                &plan,
                None,
                workers,
                None,
                Default::default(),
            )
            .unwrap()
        };
        let id = plan.last_key_value().unwrap().0.as_str();
        let mut cancelled = open(2);
        cancelled.record(id, Duration::from_secs(100));
        drop(cancelled);
        assert!(open(2).predictions().is_empty());
        let mut completed = open(2);
        let observed = |peak, occupied_us| super::super::observations::Resources {
            occupied_us,
            peak_bytes: Some(peak),
            samples: 1,
            queue_us: 900,
        };
        completed.observe(id, observed(600, 1200));
        completed.observe(id, Default::default());
        completed.record(id, Duration::from_micros(300));
        completed.save(Observations::default()).unwrap();
        let repeated = open(2);
        assert_eq!(repeated.predictions()[id], 300);
        assert_eq!(repeated.reservation(id, 0), 600);
        assert_eq!(repeated.reservation(id, 800), 800);
        assert_eq!(open(3).reservation(id, 800), 800);
        assert!(open(3).predictions().is_empty());
        let mut dispatched = super::super::dispatch(&plan, 2, Some(repeated.predictions()));
        assert_eq!(dispatched.next().unwrap().0, id);
        assert_eq!(dispatched.count() + 1, plan.len());
        assert!(repeated.forecast.times.is_empty());
        for value in [400, 200] {
            let mut sample = open(2);
            sample.observe(id, observed(200, value + 900));
            sample.record(id, Duration::from_micros(value));
            sample.save(Observations::default()).unwrap();
        }
        assert_eq!(open(2).forecast.times[id], [1100, 1200, 1300]);
        assert_eq!(open(2).predictions()[id], 300);
        assert_eq!(open(2).reservation(id, 800), 600);
        assert!(open(3).forecast.times.is_empty());
    }

    #[test]
    fn sharing_setup_counts_worker_time_without_inventing_service_time() {
        use crate::checks::{observations, ready, results::Results, workers};

        let fixture = Fixture::new();
        let plan = super::super::CHECKS
            .iter()
            .take(2)
            .map(|check| {
                (
                    check.id.to_string(),
                    check.plan(&mut Default::default()).unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let ids = || plan.keys().map(String::as_str);
        let open = || {
            History::open(
                &fixture.0.0,
                Scope::Focused,
                &plan,
                None,
                2,
                None,
                Default::default(),
            )
            .unwrap()
        };
        let owner = ids().next().unwrap();
        // Older runs only measured service. They can still inform dispatch.
        for _ in 0..3 {
            let mut old = open();
            old.record(owner, Duration::from_micros(40));
            old.save(Observations::default()).unwrap();
        }
        assert_eq!(open().predictions()[owner], 40);
        for _ in 0..3 {
            let mut history = open();
            assert!(history.forecast.times.is_empty());
            let mut results = Results::new(ids()).unwrap();
            let mut run = observations::Run::new(
                crate::checks::results::Display::Final,
                std::time::Instant::now(),
                false,
            );
            let queue = ready::Ready::new(plan.keys().map(|id| ready::Entry {
                id,
                task: id,
                hints: Default::default(),
                bytes: 0,
            }));
            workers::run(
                2,
                true,
                queue,
                |id| {
                    let service = (id == owner).then_some(Duration::from_micros(40));
                    workers::Attempt::Finished(Ok(String::new()), service)
                },
                |rx| results.collect(rx, Some(&mut history), None, &mut run, None),
            )
            .unwrap();
            history.save(Observations::default()).unwrap();
        }
        let repeated = open();
        assert_eq!(repeated.predictions(), &BTreeMap::from([(owner, 40)]));
        assert_eq!(repeated.forecast.times.len(), 2);
        assert!(repeated.forecast.times.values().all(|range| range[0] > 0));
    }

    #[test]
    fn concurrent_publication_never_replaces_a_record() {
        let fixture = Fixture::new();
        let store = &fixture.0;
        let timestamp = Duration::from_secs(17);
        std::thread::scope(|scope| {
            let workers = (0..4)
                .map(|id| {
                    scope.spawn(move || {
                        store.publish(
                            timestamp,
                            Scope::Focused,
                            Timings::from([(42, id)]),
                            Observations::default(),
                        )
                    })
                })
                .collect::<Vec<_>>();
            let successes = workers
                .into_iter()
                .map(|w| w.join().unwrap())
                .filter(Result::is_ok)
                .count();
            assert_eq!(successes, 1);
        });
        let mut ids = Vec::new();
        store
            .visit(timestamp, false, |data, _| ids.push(data[&42]))
            .unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(store.0.read_dir().unwrap().count(), 1);
    }
}
