//! The same work for many things at once, on all cores if there is enough of it. The results keep their order.
//!
//! A small script is compiled sooner than the threads have woken up, so it stays on the one it is on.

use rayon::prelude::*;

/// From how many functions on more than one core is worth it.
const ENOUGH: usize = 128;
/// What one core takes at a time, at least.
const SHARE: usize = 16;

/// What `work` makes of each, by its place in `items`.
pub(crate) fn of_each<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    if items.len() < ENOUGH {
        return items
            .iter()
            .enumerate()
            .map(|(at, item)| work(at, item))
            .collect();
    }
    let all = items.par_iter().enumerate().with_min_len(SHARE);
    all.map(|(at, item)| work(at, item)).collect()
}

/// From how many bytes of source on more than one core is worth it to read them.
const MUCH: usize = 16 * 1024;

/// What `work` makes of each of `files`, by its place.
pub(crate) fn of_files<R: Send>(files: &[crate::File<'_>], work: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let much = files.len() > 1 && files.iter().map(|file| file.source.len()).sum::<usize>() >= MUCH;
    match much {
        true => (0..files.len()).into_par_iter().with_max_len(1).map(|at| work(at)).collect(),
        false => (0..files.len()).map(work).collect(),
    }
}

/// The same for work that changes them.
pub(crate) fn in_each<T: Send, R: Send>(
    items: &mut [T],
    work: impl Fn(usize, &mut T) -> R + Sync,
) -> Vec<R> {
    if items.len() < ENOUGH {
        return items
            .iter_mut()
            .enumerate()
            .map(|(at, item)| work(at, item))
            .collect();
    }
    let all = items.par_iter_mut().enumerate().with_min_len(SHARE);
    all.map(|(at, item)| work(at, item)).collect()
}
