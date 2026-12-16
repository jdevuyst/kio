//! One live sample belongs to the worker doing the work. Use direct child
//! handles as roots. Never charge a job for other workers or machine load.
use std::{
    cell::RefCell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Active {
    children: Mutex<Vec<u32>>,
    wait_us: AtomicU64,
    compiler_us: AtomicU64,
}

#[derive(Clone, Default)]
pub struct JobProbe(Arc<Active>);

thread_local! {
    static CURRENT: RefCell<Option<JobProbe>> = const { RefCell::new(None) };
}

impl JobProbe {
    /// Associate only synchronous operations on this thread with the job.
    pub fn measure<T>(&self, work: impl FnOnce() -> T) -> T {
        struct Reset(Option<JobProbe>);
        impl Drop for Reset {
            fn drop(&mut self) {
                CURRENT.replace(self.0.take());
            }
        }
        let _reset = Reset(CURRENT.replace(Some(self.clone())));
        work()
    }

    pub fn waited(&self) -> Duration {
        Duration::from_micros(self.0.wait_us.load(Relaxed))
    }

    pub fn waited_for_compiler(&self) -> Duration {
        Duration::from_micros(self.0.compiler_us.load(Relaxed))
    }

    /// Track a direct child until it is reaped or the launcher drops it.
    /// A script can have several commands running at the same time.
    #[must_use]
    pub fn observe_child(pid: u32) -> impl Drop {
        let job = CURRENT.with(|p| p.borrow().clone());
        if let Some(job) = &job {
            job.0
                .children
                .lock()
                .expect("job children poisoned")
                .push(pid);
        }
        Child(job, pid)
    }

    pub fn memory_bytes(&self) -> Option<u64> {
        let children = self.0.children.lock().ok()?.clone();
        if children.is_empty() || children.len() > 256 {
            return None;
        }
        // Don't block a launcher while reading process information.
        let mut left = 256;
        let mut bytes = 0_u64;
        for &pid in &children {
            bytes = bytes.checked_add(tree(pid, std::process::id(), &mut left)?)?;
        }
        (bytes > 0 && *self.0.children.lock().ok()? == children).then_some(bytes)
    }
}

pub(crate) enum Queue {
    Compiler,
    Resource,
}

pub(crate) struct Wait(Option<(JobProbe, Instant)>, Queue);

pub(crate) fn waiting(queue: Queue) -> Wait {
    Wait(
        CURRENT.with(|p| p.borrow().clone().map(|job| (job, Instant::now()))),
        queue,
    )
}

impl Wait {
    fn finish(&mut self, elapsed: impl FnOnce(Instant) -> Duration) {
        if let Some((job, start)) = self.0.take() {
            let us = elapsed(start).as_micros() as u64;
            job.0.wait_us.fetch_add(us, Relaxed);
            if matches!(self.1, Queue::Compiler) {
                job.0.compiler_us.fetch_add(us, Relaxed);
            }
        }
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        self.finish(|start| start.elapsed());
    }
}

struct Child(Option<JobProbe>, u32);

impl Drop for Child {
    fn drop(&mut self) {
        if let Some(job) = &self.0 {
            let mut active = job.0.children.lock().expect("job children poisoned");
            if let Some(index) = active.iter().position(|id| *id == self.1) {
                active.swap_remove(index);
            }
        }
    }
}

// A resident set can shrink when the OS compresses or swaps out pages.
// Estimate demand including those pages when possible. Summing the tree
// can count shared pages twice. Discard partial and oversized walks.
fn tree(pid: u32, parent: u32, left: &mut usize) -> Option<u64> {
    *left = left.checked_sub(1)?;
    let (mut total, children) = process(pid, parent)?;
    for child in children {
        total = total.checked_add(tree(child, pid, left)?)?;
    }
    Some(total)
}

#[cfg(target_os = "macos")]
fn process(pid: u32, parent: u32) -> Option<(u64, Vec<u32>)> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskallinfo>::zeroed();
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v0>::zeroed();
    let mut children = [0_i32; 256];
    // SAFETY: the native calls use byte lengths for both destination
    // buffers. Only assume an initialized result for a complete record.
    let (info, usage, n) = unsafe {
        let size = std::mem::size_of_val(&info) as i32;
        if libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDTASKALLINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        ) != size
        {
            return None;
        }
        if libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V0, usage.as_mut_ptr().cast()) != 0 {
            return None;
        }
        let count = libc::proc_listchildpids(
            pid as i32,
            children.as_mut_ptr().cast(),
            std::mem::size_of_val(&children) as i32,
        );
        (
            info.assume_init(),
            usage.assume_init(),
            usize::try_from(count).ok()?,
        )
    };
    if info.pbsd.pbi_ppid != parent || n >= children.len() {
        return None;
    }
    Some((
        usage.ri_phys_footprint.max(usage.ri_resident_size),
        children[..n].iter().map(|p| *p as u32).collect(),
    ))
}

#[cfg(any(target_os = "linux", test))]
fn linux_bytes(rss: &str, swap: Option<&str>) -> Option<u64> {
    let kb = |s: &str| s.strip_suffix(" kB")?.trim().parse::<u64>().ok();
    let swapped = match swap {
        Some(s) => kb(s)?,
        None => 0,
    };
    kb(rss)?.checked_add(swapped)?.checked_mul(1024)
}

#[cfg(target_os = "linux")]
fn process(pid: u32, parent: u32) -> Option<(u64, Vec<u32>)> {
    let root = std::path::PathBuf::from(format!("/proc/{pid}"));
    let status = std::fs::read_to_string(root.join("status")).ok()?;
    let field = |name| status.lines().find_map(|line| line.strip_prefix(name));
    if field("PPid:")?.trim().parse::<u32>().ok()? != parent {
        return None;
    }
    let bytes = linux_bytes(field("VmRSS:")?, field("VmSwap:"))?;
    let mut children = Vec::new();
    for entry in std::fs::read_dir(root.join("task")).ok()? {
        let list = std::fs::read_to_string(entry.ok()?.path().join("children")).ok()?;
        for id in list.split_ascii_whitespace() {
            if children.len() >= 256 {
                return None;
            }
            children.push(id.parse().ok()?);
        }
    }
    Some((bytes, children))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn process(_: u32, _: u32) -> Option<(u64, Vec<u32>)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_for_paged_out_memory_without_accepting_bad_units() {
        assert_eq!(linux_bytes(" 2 kB", Some(" 5 kB")), Some(7 * 1024));
        assert_eq!(linux_bytes(" 2 kB", None), Some(2 * 1024));
        assert_eq!(linux_bytes(" 2 kB", Some(" 3 MB")), None);
        assert_eq!(linux_bytes("18446744073709551615 kB", Some(" 1 kB")), None);
    }

    #[test]
    fn observations_are_scoped_and_waiting_is_separate() {
        let first = JobProbe::default();
        let other = JobProbe::default();
        let children = |probe: &JobProbe| probe.0.children.lock().unwrap().clone();
        first.measure(|| {
            let early = JobProbe::observe_child(42);
            other.measure(|| {
                waiting(Queue::Compiler).finish(|_| Duration::from_micros(50));
                assert!(children(&other).is_empty());
            });
            let later = JobProbe::observe_child(43);
            assert_eq!(children(&first), [42, 43]);
            drop(early);
            assert_eq!(children(&first), [43]);
            drop(later);
        });
        assert!(children(&first).is_empty());
        assert_eq!(first.waited(), Duration::ZERO);
        other.measure(|| waiting(Queue::Resource).finish(|_| Duration::from_micros(30)));
        assert_eq!(other.waited_for_compiler(), Duration::from_micros(50));
        assert_eq!(other.waited(), Duration::from_micros(80));
        assert_eq!(first.memory_bytes(), None);
    }
}
