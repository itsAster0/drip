//! How much time the system gives a thread.

/// A thread of a worker takes the time that the screen leaves, as Android's own `THREAD_PRIORITY_BACKGROUND` does.
pub fn in_background() {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        // SAFETY: it takes three numbers. `PRIO_PROCESS` and 0 are the thread that calls it. If it can't, nothing changes.
        unsafe { setpriority(0, 0, 10) };
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::in_background;

    /// The 19th of the numbers in `proc(5)`. The name before them can have spaces, and is in brackets.
    fn nice() -> i32 {
        let stat = std::fs::read_to_string("/proc/thread-self/stat").unwrap();
        let after = stat.rsplit_once(')').unwrap().1;
        after.split_whitespace().nth(16).unwrap().parse().unwrap()
    }

    #[test]
    fn only_the_thread_that_asks_waits_for_others() {
        let before = nice();
        let other = std::thread::spawn(|| {
            in_background();
            nice()
        });
        assert_eq!(other.join().unwrap(), 10);
        assert_eq!(nice(), before);
    }
}
