//! How long the thread worked, for `slow`.

/// Thread CPU time in nanoseconds on Android and Linux, excluding OS preemption when the phone is busy.
#[cfg(all(
    any(
        target_os = "android",
        all(target_os = "linux", target_pointer_width = "64")
    ),
    not(miri)
))]
pub fn cpu_ns() -> u64 {
    const CLOCK_THREAD_CPUTIME_ID: i32 = 3;
    #[repr(C)]
    struct Timespec {
        tv_sec: std::ffi::c_long,
        tv_nsec: std::ffi::c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clock_id: i32, tp: *mut Timespec) -> i32;
    }
    let mut ts = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid aligned pointer to a `Timespec` as Android and Linux with 64 bits have it. With 32 bits, Linux may have a longer one.
    if unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &raw mut ts) } != 0 {
        return 0;
    }
    let sec = u64::try_from(ts.tv_sec).unwrap_or(0);
    let nsec = u64::try_from(ts.tv_nsec).unwrap_or(0);
    sec.saturating_mul(1_000_000_000).saturating_add(nsec)
}

/// Fallback monotonic clock on platforms without Linux/Android `CLOCK_THREAD_CPUTIME_ID`, and under Miri.
#[cfg(not(all(
    any(
        target_os = "android",
        all(target_os = "linux", target_pointer_width = "64")
    ),
    not(miri)
)))]
pub fn cpu_ns() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    u64::try_from(START.get_or_init(Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}
