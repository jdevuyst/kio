//! Schedule independent typechecks against one immutable package snapshot.
//! Import levels determine diagnostic and commit order. A worker can start a
//! consumer as soon as its own providers succeed, even if an unrelated
//! module in an earlier level is still busy.

use std::collections::{BTreeMap, BTreeSet};

#[cfg(feature = "parallel")]
#[derive(Clone, Copy)]
struct Position {
    level: usize,
    slot: usize,
}

#[cfg(feature = "parallel")]
struct Links {
    pending: usize,
    consumers: Vec<Position>,
}

pub(crate) struct ModuleSchedule<T> {
    pub(crate) levels: Vec<Vec<T>>,
    #[cfg(feature = "parallel")]
    links: Option<Vec<Vec<Links>>>,
}

impl<T> ModuleSchedule<T> {
    pub(super) fn new<'a>(
        deps: BTreeMap<&'a str, BTreeSet<&'a str>>,
        mut item: impl FnMut(&'a str) -> T,
    ) -> Self {
        let mut pending = BTreeMap::new();
        let mut consumers = BTreeMap::<_, Vec<_>>::new();
        let mut ready = BTreeSet::new();
        for (&path, imports) in &deps {
            if imports.is_empty() {
                ready.insert(path);
            }
            pending.insert(path, imports.len());
            for &provider in imports {
                consumers.entry(provider).or_default().push(path);
            }
        }
        let mut order = Vec::new();
        while !ready.is_empty() {
            let level = std::mem::take(&mut ready);
            for path in &level {
                pending.remove(path);
                for &next in consumers.get(path).into_iter().flatten() {
                    let count = pending.get_mut(next).expect("importer follows provider");
                    *count -= 1;
                    if *count == 0 {
                        ready.insert(next);
                    }
                }
            }
            order.push(level);
        }
        // Public callers normally check for cycles first. Keep the fallback
        // order deterministic for an unchecked package in a release build.
        let acyclic = pending.is_empty();
        if !acyclic {
            debug_assert!(false, "check for import cycles before scheduling modules");
            order.push(pending.into_keys().collect());
        }
        #[cfg(feature = "parallel")]
        // When every item needs the entire preceding level there is
        // nothing to overlap. Retain indexed bulk iteration in that case.
        let links = (acyclic
            && order
                .windows(2)
                .any(|pair| pair[1].iter().any(|name| !pair[0].is_subset(&deps[name]))))
        .then(|| {
            let mut positions = BTreeMap::new();
            for (level, names) in order.iter().enumerate() {
                for (slot, path) in names.iter().enumerate() {
                    positions.insert(*path, Position { level, slot });
                }
            }
            order
                .iter()
                .map(|names| {
                    names
                        .iter()
                        .map(|path| Links {
                            pending: deps[path].len(),
                            consumers: consumers
                                .get(path)
                                .into_iter()
                                .flatten()
                                .map(|next| positions[next])
                                .collect(),
                        })
                        .collect()
                })
                .collect()
        });
        let levels = order
            .into_iter()
            .map(|names| names.into_iter().map(&mut item).collect())
            .collect();
        Self {
            levels,
            #[cfg(feature = "parallel")]
            links,
        }
    }
}

#[cfg(any(feature = "parallel", feature = "cli", test))]
impl<T> ModuleSchedule<T> {
    fn by_level<R>(
        &self,
        cancelled: impl Fn() -> bool,
        check_level: impl Fn(&[T]) -> Vec<R>,
        failed: impl Fn(&R) -> bool,
    ) -> Option<Vec<Vec<R>>> {
        let mut results = Vec::new();
        for level in &self.levels {
            if cancelled() {
                return None;
            }
            let entries = check_level(level);
            if cancelled() {
                return None;
            }
            let stop = entries.iter().any(&failed);
            results.push(entries);
            if stop {
                break;
            }
        }
        Some(results)
    }

    #[cfg(not(feature = "parallel"))]
    pub(crate) fn check<R>(
        &self,
        _parallel: bool,
        cancelled: impl Fn() -> bool,
        check: impl Fn(&T) -> R,
        failed: impl Fn(&R) -> bool,
    ) -> Option<Vec<Vec<R>>> {
        self.by_level(
            cancelled,
            |level| level.iter().map(&check).collect(),
            failed,
        )
    }
}

#[cfg(feature = "parallel")]
mod parallel {
    use super::{ModuleSchedule, Position};
    use rayon::prelude::*;
    use std::sync::Mutex;

    struct State<R> {
        pending: Vec<Vec<usize>>,
        results: Vec<Vec<Option<R>>>,
        // Exclusive. A failure retains the whole failing level. Cancellation
        // discards the entire request, including any work already in flight.
        limit: usize,
    }

    impl<T: Sync> ModuleSchedule<T> {
        pub(crate) fn check<R: Send>(
            &self,
            parallel: bool,
            cancelled: impl Fn() -> bool + Sync,
            check: impl Fn(&T) -> R + Sync,
            failed: impl Fn(&R) -> bool + Sync,
        ) -> Option<Vec<Vec<R>>> {
            if !parallel || rayon::current_num_threads() == 1 {
                return self.by_level(
                    cancelled,
                    |level| level.iter().map(&check).collect(),
                    failed,
                );
            }
            let Some(links) = &self.links else {
                return self.by_level(
                    cancelled,
                    |level| level.par_iter().map(&check).collect(),
                    failed,
                );
            };
            let state = Mutex::new(State {
                pending: links
                    .iter()
                    .map(|level| level.iter().map(|node| node.pending).collect())
                    .collect(),
                results: self
                    .levels
                    .iter()
                    .map(|level| level.iter().map(|_| None).collect())
                    .collect(),
                limit: self.levels.len(),
            });
            // No worker waits for a predecessor or runs a user check under
            // the lock. Only the last successful provider releases a task.
            let work = |pos: Position| {
                if pos.level >= state.lock().unwrap().limit {
                    return Vec::new();
                }
                if cancelled() {
                    state.lock().unwrap().limit = 0;
                    return Vec::new();
                }
                let result = check(&self.levels[pos.level][pos.slot]);
                let error = failed(&result);
                let mut state = state.lock().unwrap();
                state.results[pos.level][pos.slot] = Some(result);
                if error {
                    state.limit = state.limit.min(pos.level + 1);
                }
                let mut ready = Vec::new();
                for &next in &links[pos.level][pos.slot].consumers {
                    if next.level < state.limit {
                        let count = &mut state.pending[next.level][next.slot];
                        *count -= 1;
                        if *count == 0 {
                            ready.push(next);
                        }
                    }
                }
                ready
            };
            rayon::scope(|scope| {
                for slot in 0..self.levels[0].len() {
                    dispatch(scope, &work, Position { level: 0, slot });
                }
            });
            let State { results, limit, .. } = state.into_inner().unwrap();
            if limit == 0 || cancelled() {
                return None;
            }
            Some(
                results
                    .into_iter()
                    .take(limit)
                    .map(|level| {
                        level
                            .into_iter()
                            .map(|r| r.expect("all retained modules completed"))
                            .collect()
                    })
                    .collect(),
            )
        }
    }

    fn dispatch<'s>(
        scope: &rayon::Scope<'s>,
        work: &'s (impl Fn(Position) -> Vec<Position> + Sync),
        pos: Position,
    ) {
        scope.spawn(move |scope| {
            for next in work(pos) {
                dispatch(scope, work, next);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn diamond() -> ModuleSchedule<&'static str> {
        ModuleSchedule::new(
            BTreeMap::from([
                ("a", BTreeSet::new()),
                ("b", BTreeSet::new()),
                ("c", BTreeSet::from(["a"])),
                ("d", BTreeSet::from(["a", "b"])),
                ("e", BTreeSet::from(["c", "d"])),
            ]),
            |p| p,
        )
    }

    #[test]
    fn commit_the_same_prefix_for_every_set_of_failures() {
        let schedule = diamond();
        assert_eq!(schedule.levels, [vec!["a", "b"], vec!["c", "d"], vec!["e"]]);
        let id = |p: &&str| 1usize << (p.as_bytes()[0] - b'a');
        for failures in 0..32usize {
            let failed = |n: &usize| failures & n != 0;
            let expected = schedule.check(false, || false, id, failed);
            let finished = AtomicUsize::new(0);
            let actual = schedule.check(
                true,
                || false,
                |p| {
                    let prerequisites = match *p {
                        "c" => 1,
                        "d" => 3,
                        "e" => 12,
                        _ => 0,
                    };
                    let ready = finished.load(Ordering::SeqCst);
                    assert_eq!(ready & prerequisites, prerequisites);
                    assert_eq!(failures & prerequisites, 0);
                    let bit = id(p);
                    assert_eq!(finished.fetch_or(bit, Ordering::SeqCst) & bit, 0);
                    bit
                },
                failed,
            );
            assert_eq!(actual, expected, "failures {failures:05b}");
        }
    }

    #[cfg(feature = "parallel")]
    #[test]
    fn ready_consumer_runs_before_an_unrelated_failure_in_the_prior_level() {
        use std::sync::{Mutex, mpsc};
        use std::time::Duration;

        let workers = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let (send, receive) = mpsc::channel();
        let receive = Mutex::new(receive);
        let result = workers.install(|| {
            diamond().check(
                true,
                || false,
                |&name| {
                    match name {
                        "b" => receive
                            .lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(15))
                            .expect("c only depends on a"),
                        "c" => send.send(()).unwrap(),
                        "a" => (),
                        _ => panic!("a failed provider cannot release {name}"),
                    }
                    name
                },
                |name| matches!(*name, "b" | "c"),
            )
        });
        assert_eq!(result, Some(vec![vec!["a", "b"]]));
    }

    #[test]
    fn cancellation_discards_the_whole_run() {
        let cancelled = AtomicBool::new(false);
        for parallel in [false, true] {
            cancelled.store(false, Ordering::SeqCst);
            let result = diamond().check(
                parallel,
                || cancelled.load(Ordering::SeqCst),
                |&name| {
                    if name == "c" {
                        cancelled.store(true, Ordering::SeqCst);
                    }
                    assert_ne!(name, "e");
                },
                |_| false,
            );
            assert!(result.is_none());
        }
    }
}
