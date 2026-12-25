//! [`hold_gpu`]: an app keeps a window that opened on the CPU there while other work of its own is
//! in the graphics driver, so the UI thread doesn't wait on a lock that work holds. Linux only
//! (`linux::handover`); elsewhere a hold changes nothing.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// How many holds are alive, and whether there ever was one.
#[derive(Debug)]
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
struct Holds {
    alive: AtomicUsize,
    ever: AtomicBool,
}

static HOLDS: Holds = Holds::new();

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
impl Holds {
    const fn new() -> Self { Holds { alive: AtomicUsize::new(0), ever: AtomicBool::new(false) } }

    fn hold(&'static self) -> GpuHold {
        self.ever.store(true, Ordering::SeqCst);
        self.alive.fetch_add(1, Ordering::SeqCst);
        GpuHold(self)
    }

    fn held(&self) -> bool { self.alive.load(Ordering::SeqCst) > 0 }

    fn ever_held(&self) -> bool { self.ever.load(Ordering::SeqCst) }
}

/// While one is alive, a window that opened on the CPU stays there. Dropping the last lets the
/// GPU start at the window's next turn; it wakes nothing, so the app wakes its window after.
///
/// In an app that has ever taken one, a CPU frame that needs a GPU-only part is painted without
/// that part instead of keeping the window's last frame, for as long as the CPU draws the window.
/// Not so for a part [`NeedsGpu::is_degradable`] excludes (Slug's coverage, an outline glyph the
/// CPU can't fill, an unknown kind): that frame keeps the last one, so the window isn't live.
///
/// [`NeedsGpu::is_degradable`]: crate::render::cpu_boot::NeedsGpu::is_degradable
#[derive(Debug)]
#[must_use = "the hold ends when this is dropped"]
pub struct GpuHold(&'static Holds);

impl Drop for GpuHold {
    fn drop(&mut self) { self.0.alive.fetch_sub(1, Ordering::SeqCst); }
}

/// Keeps windows that open, or are still, on the CPU there until the [`GpuHold`] is dropped. A
/// window already handed to the GPU stays on it. Linux only; elsewhere it changes nothing.
pub fn hold_gpu() -> GpuHold { HOLDS.hold() }

/// Whether a hold is alive: the UI thread stays out of the driver.
#[cfg(target_os = "linux")]
pub(crate) fn held() -> bool { HOLDS.held() }

/// Whether this process ever took a hold.
#[cfg(target_os = "linux")]
pub(crate) fn ever_held() -> bool { HOLDS.ever_held() }

#[cfg(test)]
#[path = "gpu_hold_tests.rs"]
mod tests;
