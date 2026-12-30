//! Bounded work on independent files in a private language staging directory.
use super::*;
use std::{sync::atomic::AtomicUsize, thread};

/// Keep at most four files in flight. Join even on error so the caller can
/// discard or publish the whole directory without any writers left behind.
pub fn for_each<T: Sync>(
    files: &[T],
    j: &Job,
    work: impl Fn(&T) -> Result<()> + Sync,
) -> Result<()> {
    let width = thread::available_parallelism()
        .map_or(2, usize::from)
        .min(4)
        .min(files.len());
    let next = AtomicUsize::new(0);
    let worker = || -> Result<()> {
        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
            j.check()?;
            if let Err(error) = work(file) {
                next.store(files.len(), Ordering::Relaxed);
                return Err(error);
            }
        }
        Ok(())
    };
    if width <= 1 {
        return worker();
    }
    thread::scope(|scope| {
        let workers: Vec<_> = (0..width).map(|_| scope.spawn(worker)).collect();
        for handle in workers {
            handle.join().map_err(|_| anyhow!("语言包处理线程中断"))??;
        }
        Ok(())
    })
}
