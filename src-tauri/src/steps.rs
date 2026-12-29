//! Lets a test count how much work something is. Unlike the time it takes, that is the same on a busy
//! computer.

/// Note one step. Does nothing outside of tests.
#[inline]
pub fn count() {
    #[cfg(test)]
    COUNT.with(|steps| steps.set(steps.get() + 1));
}

#[cfg(test)]
thread_local!(static COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// How many steps `work` takes on this thread.
#[cfg(test)]
pub fn of<T>(work: impl FnOnce() -> T) -> (usize, T) {
    let before = COUNT.get();
    let done = work();
    (COUNT.get() - before, done)
}
