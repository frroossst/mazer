//! Timing output for profiling, on stderr when `MAZER_TERM_DEBUG` is set.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

static ENABLED: LazyLock<bool> = LazyLock::new(|| std::env::var_os("MAZER_TERM_DEBUG").is_some());

pub fn log(args: std::fmt::Arguments<'_>) {
    if *ENABLED {
        eprintln!("mazer-terminal: {args}");
    }
}

static FRAMES: AtomicU64 = AtomicU64::new(0);
static MICROS: AtomicU64 = AtomicU64::new(0);
static WORST: AtomicU64 = AtomicU64::new(0);

/// Times one frame; every 120 frames logs the mean and worst frame time.
pub struct FrameTimer(Option<Instant>);

impl FrameTimer {
    pub fn start() -> Self {
        Self(ENABLED.then(Instant::now))
    }
}

impl Drop for FrameTimer {
    fn drop(&mut self) {
        let Some(start) = self.0 else { return };
        let us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
        MICROS.fetch_add(us, Ordering::Relaxed);
        WORST.fetch_max(us, Ordering::Relaxed);
        let n = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
        if n % 120 == 0 {
            let total = MICROS.swap(0, Ordering::Relaxed);
            let worst = WORST.swap(0, Ordering::Relaxed);
            log(format_args!("frames {n}: mean {} us, worst {worst} us", total / 120));
        }
    }
}
