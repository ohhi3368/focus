//! Platform-specific input observation, isolated to this module.
//!
//! Everything above this line — the state machine, the monitor loop, the whole
//! frontend — is platform-agnostic and must stay that way.

//! The contract is a single function: `last_input_tick`. Callers only ever
//! compare consecutive values for inequality, so any monotonic per-millisecond
//! counter works — a platform that reports idle *duration* instead (macOS's
//! `CGEventSourceSecondsSinceLastEventType`) can synthesise one as
//! `now_ms - idle_ms`.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::last_input_tick;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::last_input_tick;

#[cfg(not(any(windows, target_os = "macos")))]
mod fallback;
#[cfg(not(any(windows, target_os = "macos")))]
pub use fallback::last_input_tick;
