//! The one way work is spread over threads (decision 0003: one executor), on the standard library's scoped threads
//! until rayon is admitted (decision 0015).
//!
//! Each piece is taken by whichever thread is free next, so pieces of uneven cost even out, and the results come back
//! in the order of the pieces, so the same work gives the same answer on any number of threads. Where a thread cannot
//! be started (WebAssembly with no threads, a machine out of them), its share is done on the calling thread: nothing
//! is lost, it is only slower.

use std::num::NonZeroUsize;
use std::sync::Mutex;

/// The most threads the executor starts, whatever the machine has.
pub const MOST_WORKERS: usize = 64;

/// How many threads work at once by default: the machine's own count, as the system says it (within any limit set on
/// the process), held to [`MOST_WORKERS`], and 1 where it says none.
#[must_use]
pub fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, NonZeroUsize::get).min(MOST_WORKERS)
}

/// `each` applied to every item of `items` on up to `workers` threads (the calling thread among them), the results in
/// the items' order. A result is held until all are done, so a caller counts what they hold together.
pub fn map<T: Sync, R: Send>(items: &[T], workers: usize, each: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let queue = Mutex::new(items.iter().enumerate());
    let mut done = spread(workers.min(items.len()), || {
        let mut done = Vec::new();
        while let Some((i, item)) = next(&queue) {
            done.push((i, each(item)));
        }
        done
    });
    done.sort_unstable_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, result)| result).collect()
}

/// `each` given every item of `items` to change, with its place, on up to `workers` threads. Each item is given to
/// one thread alone.
pub fn each_mut<T: Send>(items: &mut [T], workers: usize, each: impl Fn(usize, &mut T) + Sync) {
    let count = items.len();
    let queue = Mutex::new(items.iter_mut().enumerate());
    spread(workers.min(count), || {
        while let Some((i, item)) = next(&queue) {
            each(i, item);
        }
        Vec::<()>::new()
    });
}

/// The next piece of the queue; a queue whose lock a panicking thread left is taken up as it stands.
fn next<I: Iterator>(queue: &Mutex<I>) -> Option<I::Item> {
    queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next()
}

/// `work` run on `workers` threads at once, held to [`MOST_WORKERS`], the calling thread one of them, and what each
/// gave, joined. A thread that cannot be started leaves its share to those that did, the calling thread at least.
fn spread<R: Send>(workers: usize, work: impl Fn() -> Vec<R> + Sync) -> Vec<R> {
    let workers = workers.min(MOST_WORKERS);
    if workers <= 1 {
        return work();
    }
    std::thread::scope(|scope| {
        let started: Vec<_> =
            (1..workers).filter_map(|_| std::thread::Builder::new().spawn_scoped(scope, &work).ok()).collect();
        let mut all = work();
        for thread in started {
            match thread.join() {
                Ok(done) => all.extend(done),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_come_back_in_order_on_any_number_of_threads() {
        let items: Vec<u64> = (0..1_000).collect();
        let once = map(&items, 1, |x| x * x + 7);
        for workers in [0, 2, 3, 8, 200] {
            assert_eq!(map(&items, workers, |x| x * x + 7), once, "{workers} threads");
        }
        assert_eq!(map(&[] as &[u8], 4, |x| *x), Vec::<u8>::new());
    }

    #[test]
    fn each_item_is_changed_once_with_its_place() {
        for workers in [1, 5, 16] {
            let mut items = vec![0usize; 777];
            each_mut(&mut items, workers, |i, item| *item += i + 1);
            assert!(items.iter().enumerate().all(|(i, item)| *item == i + 1), "{workers} threads");
        }
    }

    #[test]
    fn no_more_threads_work_than_the_cap_however_many_are_asked() {
        // Each thread that works gives its id once: as many as were started, the calling thread among them.
        let ran = spread(1_000, || vec![std::thread::current().id()]);
        assert!(
            (1..=MOST_WORKERS).contains(&ran.len()),
            "{} threads worked, past the cap of {MOST_WORKERS}",
            ran.len()
        );
        let items: Vec<u64> = (0..4_000).collect();
        assert_eq!(map(&items, 1_000, |x| x + 1), items.iter().map(|x| x + 1).collect::<Vec<_>>());
        let mut changed = items.clone();
        each_mut(&mut changed, 1_000, |_, x| *x += 1);
        assert_eq!(changed, items.iter().map(|x| x + 1).collect::<Vec<_>>());
    }

    #[test]
    fn the_default_is_at_least_one_and_at_most_the_cap() {
        assert!((1..=MOST_WORKERS).contains(&workers()));
    }
}
