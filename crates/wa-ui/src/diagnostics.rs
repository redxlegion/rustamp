//! Diagnostics that show whether the application is still working.
//!
//! A window that never appears has two causes: the application is stuck in
//! the presentation path, or it runs and never paints. The watchdog tells
//! the two apart. It watches the event loop's tick and the number of frames
//! drawn, and says which of the two stopped.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The event loop's last tick, in milliseconds since the process started.
static TICK: AtomicU64 = AtomicU64::new(0);
/// The number of frames drawn.
static FRAMES: AtomicU64 = AtomicU64::new(0);
/// Whether the event loop has run at all.
static STARTED: AtomicU64 = AtomicU64::new(0);
/// The process start.
static START: OnceLock<Instant> = OnceLock::new();

/// How long the event loop may be quiet before the application counts as
/// stuck.
const STALL: Duration = Duration::from_secs(2);
/// How long the application may take to run its event loop for the first
/// time before it counts as stuck.
const SILENT: Duration = Duration::from_secs(10);

/// How many frames a second the application draws before the pointer waits.
///
/// The pointer is answered between the frames, so a rate far below this one
/// makes the application feel slow. The rate is worth a line of its own
/// then: it says that the presentation path is the problem.
const SLOW_RATE: u64 = 20;

/// Milliseconds since the process started.
fn millis() -> u64 {
    let start = *START.get_or_init(Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// Records that the event loop ran.
pub fn tick() {
    TICK.store(millis() + 1, Ordering::Relaxed);
    STARTED.store(1, Ordering::Relaxed);
}

/// Records that a frame was drawn.
pub fn frame() {
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

/// The number of frames drawn so far.
#[must_use]
pub fn frames() -> u64 {
    FRAMES.load(Ordering::Relaxed)
}

/// Starts the watchdog thread.
///
/// The thread reports a stall once the event loop has been quiet for a
/// while, and a window that is never painted while the event loop still
/// runs. A watchdog that cannot be started must not stop the application,
/// so the failure is ignored.
pub fn start_watchdog() {
    let _ = std::thread::Builder::new()
        .name("rustamp-watchdog".to_owned())
        .spawn(watchdog);
}

/// The watchdog loop.
fn watchdog() {
    let mut drawn = frames();
    let mut quiet: Option<Instant> = None;
    let mut rate = (drawn, Instant::now());
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let now = Instant::now();
        let count = frames();
        // The rate says whether the application is painting as fast as the
        // display can show. A rate far above any display means the windows
        // are not being shown at all.
        let (before, since) = rate;
        let elapsed = now.duration_since(since).as_millis().max(1);
        let fps = u64::try_from(u128::from(count.saturating_sub(before)) * 1000 / elapsed)
            .unwrap_or(u64::MAX);
        tracing::debug!("the application is drawing {fps} frames a second");
        // A rate that is low enough to keep the pointer waiting is worth a
        // line of its own: the pointer is answered between the frames.
        if fps < SLOW_RATE {
            tracing::info!("the application is drawing only {fps} frames a second");
        }
        rate = (count, now);
        if STARTED.load(Ordering::Relaxed) == 0 {
            if now.elapsed() > SILENT {
                tracing::warn!(
                    "the event loop has not run for {} s; the application is stuck before its first frame",
                    now.elapsed().as_secs()
                );
            }
            continue;
        }
        let idle = millis().saturating_sub(TICK.load(Ordering::Relaxed));
        if idle > u64::try_from(STALL.as_millis()).unwrap_or(u64::MAX) {
            tracing::warn!(
                "the event loop has not run for {idle} ms; the application is stuck ({count} frames drawn so far)"
            );
            continue;
        }
        if count != drawn {
            drawn = count;
            quiet = None;
            continue;
        }
        let since = *quiet.get_or_insert(now);
        let ms = now.duration_since(since).as_millis();
        if ms > STALL.as_millis() {
            tracing::warn!(
                "the event loop runs, but no frame was drawn for {ms} ms ({count} frames drawn so far)"
            );
        }
    }
}
