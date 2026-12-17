//! Drain the first pass completely before an isolated retry. Keep the
//! original plan and tool snapshots alive across both passes.
use super::{Verdict, observations::Usage, results::Event};
use std::{
    sync::{
        Mutex,
        mpsc::{Receiver, sync_channel},
    },
    time::{Duration, Instant},
};

pub(super) struct Timing {
    pub start: Instant,
    pub occupied: Duration,
    pub service: Option<Duration>,
}

pub(super) enum Attempt {
    Finished(Verdict, Option<Duration>),
    Refused(String),
}

impl Attempt {
    pub(super) fn verdict(self) -> Verdict {
        match self {
            Self::Finished(verdict, _) => verdict,
            Self::Refused(reason) => Err(reason),
        }
    }
}

pub(super) fn run<'a, T: Sync + 'a>(
    workers: usize,
    measure: bool,
    pending: super::ready::Ready<'a, T>,
    execute: impl Fn(&T) -> Attempt + Sync,
    mut collect: impl FnMut(Receiver<Event<'a>>) -> Result<(), String>,
) -> Result<Usage, String> {
    let refused = Mutex::new(Vec::new());
    let totals = Mutex::new(Usage::default());
    let execute = &|task: &T, probe: Option<kio_ci_scheduler::JobProbe>| {
        let Some(probe) = probe else {
            return (execute(task), None);
        };
        // Include failed attempts and retries, excluding time spent
        // waiting for dispatch or reporting a result.
        let start = Instant::now();
        let result = probe.measure(|| execute(task));
        let occupied = start.elapsed();
        let mut totals = totals.lock().expect("worker totals poisoned");
        totals.occupied += occupied;
        totals.waiting += probe.waited();
        totals.compiler += probe.waited_for_compiler();
        (result, Some((start, occupied)))
    };
    std::thread::scope(|scope| {
        let (send, receive) = sync_channel(workers);
        for _ in 0..workers {
            let send = send.clone();
            let pending = &pending;
            let refused = &refused;
            std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    loop {
                        let Some((id, task, _permit)) = pending.next() else {
                            break;
                        };
                        let probe = measure.then(kio_ci_scheduler::JobProbe::default);
                        if send
                            .send(Event::Started(id, Instant::now(), probe.clone()))
                            .is_err()
                        {
                            break;
                        }
                        let (attempt, occupied) = execute(task, probe);
                        let event = match attempt {
                            Attempt::Refused(reason) if workers > 1 => {
                                refused.lock().expect("retry queue poisoned").push((
                                    id,
                                    task,
                                    reason.clone(),
                                ));
                                Event::Deferred(id, reason)
                            }
                            Attempt::Refused(reason) => Event::Finished(id, Err(reason), None),
                            Attempt::Finished(verdict, service) => Event::Finished(
                                id,
                                verdict,
                                occupied.map(|(start, occupied)| Timing {
                                    start,
                                    occupied,
                                    service,
                                }),
                            ),
                        };
                        if send.send(event).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| format!("cannot launch check worker: {e}"))?;
        }
        drop(send);
        collect(receive)
    })?;

    let retries = refused.into_inner().expect("retry queue poisoned");
    if !retries.is_empty() {
        std::thread::scope(|scope| -> Result<(), String> {
            let (send, receive) = sync_channel(1);
            std::thread::Builder::new()
                .spawn_scoped(scope, move || {
                    for (id, task, reason) in retries {
                        if send.send(Event::Retrying(id, Instant::now())).is_err() {
                            break;
                        }
                        let (attempt, _) =
                            execute(task, measure.then(kio_ci_scheduler::JobProbe::default));
                        let verdict = match attempt.verdict() {
                            Ok(detail) => Ok(format!(
                                "recovered on serial retry after {reason}\n{detail}"
                            )),
                            Err(e) => Err(format!("{reason}\nserial retry failed: {e}")),
                        };
                        // Neither attempt represents normal service time.
                        if send.send(Event::Finished(id, verdict, None)).is_err() {
                            break;
                        }
                    }
                })
                .map_err(|e| format!("cannot launch retry worker: {e}"))?;
            collect(receive)
        })?;
    }
    Ok(totals.into_inner().expect("worker totals poisoned"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{
        Operation, Task,
        logs::{Destination, record},
        results::Results,
    };
    use std::{
        collections::BTreeMap,
        fs,
        sync::atomic::{AtomicUsize, Ordering::SeqCst},
    };

    #[test]
    fn only_deferred_work_repeats_after_all_first_attempts_finish() {
        let root = std::env::temp_dir();
        let dir = root.join(format!("kio-ci-retry-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for (name, workers, repeat, ordinary_failure, expected) in [
            ("recovered", 2, true, false, 0),
            ("twice", 2, false, false, 1),
            ("other", 2, true, true, 1),
            ("serial", 1, true, false, 1),
        ] {
            let ids = ["left", "right", "ordinary"];
            let path = dir.join(name);
            let mut results = Results::new(ids).unwrap();
            let plan = ids.map(|id| {
                (
                    id.to_owned(),
                    Task::Repository(Operation::Independent(|_| {
                        unreachable!("retry fixture runs its own tasks")
                    })),
                )
            });
            let counts = ids.map(|_| AtomicUsize::new(0));
            let active = AtomicUsize::new(0);
            let finished = AtomicUsize::new(0);
            let started = Instant::now();
            let status = record(&root, Some(Destination::Explicit(&path)), |mut logs| {
                run(
                    workers,
                    false,
                    crate::checks::ready::Ready::new(
                        ids.into_iter()
                            .zip([0usize, 1, 2].iter())
                            .map(|(id, task)| crate::checks::ready::Entry {
                                id,
                                task,
                                hints: Default::default(),
                                bytes: 0,
                            }),
                    ),
                    |&job| {
                        let previous = active.fetch_add(1, SeqCst);
                        let number = counts[job].fetch_add(1, SeqCst);
                        let verdict = if number == 0 {
                            finished.fetch_add(1, SeqCst);
                            if job != 2 {
                                Attempt::Refused(format!("refusal {job}"))
                            } else if ordinary_failure {
                                Attempt::Finished(Err("exit 137: out of memory".into()), None)
                            } else {
                                Attempt::Finished(Ok("clean".into()), None)
                            }
                        } else {
                            assert_eq!(previous, 0);
                            assert_eq!(finished.load(SeqCst), 3);
                            assert_eq!(number, 1);
                            if repeat {
                                Attempt::Finished(
                                    Ok(format!("ran {job}")),
                                    Some(Duration::from_secs(1)),
                                )
                            } else {
                                Attempt::Refused("second refusal".into())
                            }
                        };
                        active.fetch_sub(1, SeqCst);
                        verdict
                    },
                    |rx| {
                        results.collect(
                            rx,
                            None,
                            None,
                            &mut crate::checks::observations::Run::new(
                                crate::checks::results::Display::Final,
                                started,
                                false,
                            ),
                            logs.as_deref_mut(),
                        )
                    },
                )?;
                results.report(
                    &BTreeMap::from(plan),
                    crate::checks::results::Display::Final,
                    started.elapsed(),
                    &[],
                )
            })
            .unwrap();
            assert_eq!(status, expected);
            let n = if workers > 1 { 2 } else { 1 };
            assert_eq!(counts.map(|count| count.into_inner()), [n, n, 1]);
            let log = fs::read_to_string(path.join("run.log")).unwrap();
            assert_eq!(log.matches(" RETRY ").count(), 2 * (n - 1));
            assert!(log.contains("Finished 3 checks"));
            assert!(log.contains("refusal 0") && log.contains("refusal 1"));
            if workers > 1 {
                assert!(log.contains(if repeat {
                    "PASS left: recovered"
                } else {
                    "serial retry failed: second refusal"
                }));
            }
            assert_eq!(fs::read_dir(path.join("checks")).unwrap().count(), 3);
            assert_eq!(
                fs::read_to_string(path.join("exit")).unwrap(),
                format!("{status}\n")
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
