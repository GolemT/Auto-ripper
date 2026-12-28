//! This entire module defines logic to get a lock on processing power. We are able
//! to start multiple processing jobs in parallel, but a transcode takes most of
//! the available compute. Therefore we let only N processes at a time transcode,
//! while the rest of the steps can happen in parallel

use std::sync::{Condvar, Mutex};

/// At most `slots` holders of a `Permit` at any time.
pub struct Limit {
    free: Mutex<usize>,
    returned: Condvar,
}

/// One taken slot; dropping it gives the slot back.
pub struct Permit<'a> {
    limit: &'a Limit,
}

impl Limit {
    /// The minimum required slot is 1, so anything lower gets ignored
    pub fn new(slots: usize) -> Self {
        Self {
            free: Mutex::new(slots.max(1)),
            returned: Condvar::new(),
        }
    }

    pub fn acquire(&self) -> Permit<'_> {
        let mut free = self.free.lock().unwrap();
        while *free == 0 {
            free = self.returned.wait(free).unwrap();
        }
        *free -= 1;
        Permit { limit: self }
    }
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.limit.free.lock().unwrap() += 1;
        self.limit.returned.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::sleep;
    use std::time::Duration;

    /// Runs `threads` threads that each hold a permit for a moment and
    /// returns how many held one at the same time, at most.
    fn max_concurrent(slots: usize, threads: usize) -> usize {
        let limit = Limit::new(slots);
        let running = AtomicUsize::new(0);
        let max_seen = AtomicUsize::new(0);

        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    // 1. take a permit (with a name, not `_`)
                    let _permit = limit.acquire();
                    // 2. running += 1. `fetch_add` returns the value *before*
                    //    the addition, so `now` = return value + 1
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    // 3. max_seen = max(max_seen, now): `fetch_max(now, ...)`
                    max_seen.fetch_max(now, Ordering::SeqCst);
                    // 4. sleep ~50 ms, so the threads overlap
                    sleep(Duration::from_millis(50));
                    // 5. running -= 1 BEFORE the permit is dropped:
                    //    otherwise a new thread can count itself in while
                    //    this one still counts as running
                    running.fetch_sub(1, Ordering::SeqCst);
                });
            }
        }); // scope waits for all threads here

        max_seen.load(Ordering::SeqCst)
    }

    #[test]
    fn one_slot_runs_one_at_a_time() {
        assert_eq!(max_concurrent(1, 4), 1);
    }

    #[test]
    fn two_slots_never_exceed_two() {
        // `<= 2`, not `== 2`: whether they really overlap depends on the
        // scheduler, and a test that sometimes fails is worse than none
        assert_eq!(max_concurrent(2, 4), 2);
    }

    #[test]
    fn panic_while_holding_a_permit_frees_the_slot() {
        let limit = Limit::new(1);
        // In a scope: a thread takes a permit and then calls `panic!()`.
        // `join()` on it returns Err; check that with `is_err()`.
        let thread = std::thread::scope(|s| {
            s.spawn(|| {
                let _permit = limit.acquire();
                panic!()
            })
            .join()
        });

        assert!(thread.is_err());
        // After that, `limit.acquire()` in the test thread must succeed.
        // If Drop doesn't return the slot, the test hangs instead of
        // failing; a hanging test counts as a failure here too.
        assert_eq!(*limit.free.lock().unwrap(), 1);
    }
}
