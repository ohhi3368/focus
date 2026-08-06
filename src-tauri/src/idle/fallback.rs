//! Input detection for platforms without a system-wide idle API available to
//! sandboxed apps — iOS and Android above all, where the OS deliberately
//! forbids observing input destined for other apps. Linux lands here too for
//! now; X11's XScreenSaver extension could fill it in, Wayland cannot.
//!
//! Returning `None` is not a degraded mode by accident: it is the contract
//! that hands detection over to the in-app listeners in `src/activity.ts`,
//! which work identically on every platform. Adding macOS later means adding
//! `macos.rs` with `CGEventSourceSecondsSinceLastEventType` and touching
//! nothing else.

pub fn last_input_tick() -> Option<u32> {
    None
}
