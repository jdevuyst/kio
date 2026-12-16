//! Current-run measurements are available even without saved history.
//! Restrict individual timings to successful, unretried checks.
use super::Resources;
use crate::checks::{Task, logs::Logs, workers::Timing};
use std::{collections::BTreeMap, time::Instant};

#[derive(serde::Serialize)]
pub(super) struct Job {
    start_us: u64,
    service_us: Option<u64>,
    #[serde(flatten)]
    resources: Resources,
}

impl Job {
    pub(super) fn new(dispatch: Instant, timing: &Timing, resources: Resources) -> Self {
        Self {
            start_us: timing.start.duration_since(dispatch).as_micros() as u64,
            service_us: timing.service.map(|d| d.as_micros().max(1) as u64),
            resources,
        }
    }

    fn end(&self) -> u64 {
        self.start_us.saturating_add(self.resources.occupied_us)
    }
}

// Events can be delivered out of order. Count only the time after all
// other jobs finished, excluding any gap before this worker started.
fn last_alone(jobs: &BTreeMap<String, Job>) -> Option<(&str, &Job, u64)> {
    let (id, last) = jobs.iter().max_by_key(|(_, job)| job.end())?;
    let other = jobs
        .iter()
        .filter(|(name, _)| *name != id)
        .map(|(_, job)| job.end())
        .max()?;
    Some((id, last, last.end() - other.max(last.start_us)))
}

#[derive(serde::Serialize)]
struct Row<'a> {
    id: &'a str,
    long: bool,
    high_memory: bool,
    #[serde(flatten)]
    job: &'a Job,
}

pub(super) fn report(
    jobs: &BTreeMap<String, Job>,
    plan: &BTreeMap<String, Task>,
    workers: usize,
    logs: Option<&mut Logs>,
) {
    if let Some(logs) = logs {
        for (id, job) in jobs {
            let hints = plan[id].hints();
            logs.timing(&Row {
                id,
                long: hints.long,
                high_memory: hints.high_memory,
                job,
            });
        }
    }
    let seconds = |us: u64| us as f64 / 1_000_000.0;
    if let Some((bytes, id)) = jobs
        .iter()
        .filter_map(|(id, job)| Some((job.resources.peak_bytes?, id)))
        .max()
    {
        eprintln!(
            "Peak       {:.1} MiB largest sampled process tree, {id}",
            bytes as f64 / 1048576.
        );
    }
    if workers > 1
        && jobs.len() == plan.len()
        && let Some((id, job, alone)) = last_alone(jobs)
    {
        eprintln!(
            "Finished last  {id} started at {:.2}s, {:.2}s alone at the end, {:.2}s total direct permit waits",
            seconds(job.start_us),
            seconds(alone),
            seconds(job.resources.queue_us)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn final_interval_depends_on_worker_times_and_excludes_gaps() {
        let job = |start_us, occupied_us| Job {
            start_us,
            service_us: None,
            resources: Resources {
                occupied_us,
                ..Resources::default()
            },
        };
        let mut jobs = BTreeMap::from([("z".into(), job(1, 7))]);
        assert!(last_alone(&jobs).is_none());
        jobs.insert("a".into(), job(3, 8));
        let observe =
            |jobs: &BTreeMap<String, Job>| last_alone(jobs).map(|(id, _, us)| (id.to_string(), us));
        assert_eq!(observe(&jobs), Some(("a".into(), 3)));
        jobs.insert("z".into(), job(0, 1));
        assert_eq!(observe(&jobs), Some(("a".into(), 8)));
        jobs.insert("z".into(), job(0, 11));
        assert_eq!(observe(&jobs).unwrap().1, 0);
    }
}
