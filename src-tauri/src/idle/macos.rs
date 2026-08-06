//! System-wide input detection for macOS.
//!
//! Untested: this cannot be compiled, let alone run, from the Windows machine
//! it was written on. The shape follows the Windows module and the documented
//! CoreGraphics behaviour, but treat it as a starting point to verify on a Mac
//! rather than as known-good code.
//!
//! Unlike Windows, macOS reports *how long* the machine has been idle rather
//! than *when* input last happened, so the tick the rest of the app expects
//! has to be reconstructed.

use std::sync::OnceLock;
use std::time::Instant;

/// `kCGEventSourceStateHIDSystemState` — the hardware event stream, which is
/// what "did the user touch this machine" means.
const HID_SYSTEM_STATE: u32 = 1;

/// `kCGAnyInputEventType`.
const ANY_INPUT_EVENT: u32 = u32::MAX;

/// Idle seconds come back as a float that wobbles in the sub-millisecond
/// range, and `now - idle` inherits that wobble. Since the monitor treats any
/// difference as fresh input, an unquantised value would report activity on
/// every single poll and the timer would never get going. Bucketing to 200ms
/// absorbs the noise while staying far below the 5s resume window.
const QUANTUM_MS: u64 = 200;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state_id: u32, event_type: u32) -> f64;
}

/// Milliseconds since this process started. Monotonic, which is all the
/// reconstructed tick needs.
fn uptime_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn last_input_tick() -> Option<u32> {
    // Safety: no pointers, no ownership — the call reads two integers and
    // returns a double.
    let idle_secs = unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT) };
    if !idle_secs.is_finite() || idle_secs < 0.0 {
        return None;
    }

    let idle_ms = (idle_secs * 1000.0) as u64;
    let when = uptime_ms().saturating_sub(idle_ms);
    Some(((when / QUANTUM_MS) * QUANTUM_MS) as u32)
}
