//! System-wide input detection for Windows.
//!
//! `GetLastInputInfo` reports the tick at which the OS last saw keyboard or
//! mouse input, anywhere on the machine — including while our window is
//! minimised, which is the whole point. Polling it is deliberately preferred
//! over a global `SetWindowsHookEx`: no injected DLL, no antivirus heuristics
//! tripping over us, and no elevation.

#[repr(C)]
struct LastInputInfo {
    cb_size: u32,
    dw_time: u32,
}

#[link(name = "user32")]
extern "system" {
    fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
}

/// Tick (ms since boot) of the most recent system-wide user input.
///
/// The value wraps every ~49.7 days, so callers must only ever compare ticks
/// for *inequality* — never with `<`.
pub fn last_input_tick() -> Option<u32> {
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        dw_time: 0,
    };
    // Safety: `info` is a correctly sized, correctly initialised LASTINPUTINFO
    // living on our stack; the call only writes `dw_time`.
    let ok = unsafe { GetLastInputInfo(&mut info) };
    if ok == 0 {
        return None;
    }
    Some(info.dw_time)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Guards the FFI declaration itself, which no amount of state-machine
    /// testing can reach.
    ///
    /// `GetLastInputInfo` returns FALSE unless `cbSize` exactly matches the
    /// struct it was compiled against, so a `Some` here is direct evidence
    /// that both the symbol and the layout are right. A wrong field order or
    /// a stray padding byte fails this test rather than silently reporting a
    /// machine that is never idle.
    #[test]
    fn reports_a_plausible_tick() {
        let tick = last_input_tick().expect("GetLastInputInfo rejected our LASTINPUTINFO");

        // Input cannot have happened in the future relative to boot, and the
        // tick counter only reaches zero in the first millisecond of uptime.
        assert!(tick > 0, "tick of 0 means the call wrote nothing");
    }
}
