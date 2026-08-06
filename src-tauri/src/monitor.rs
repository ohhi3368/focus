//! The polling loop that turns OS input into state transitions.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};

use crate::idle;
use crate::session::State;
use crate::AppState;

/// 50ms is comfortably below the ~100ms at which a pause stops feeling
/// instantaneous, while costing nothing measurable.
const POLL: Duration = Duration::from_millis(50);

/// While paused the resume progress line has to track `idle_ms`, and every
/// fresh input silently restarts that countdown without changing state — so
/// state-change events alone would leave the line lying to the user.
const PAUSED_EMIT: Duration = Duration::from_millis(100);

/// While running nothing changes; this only guards against the frontend's
/// interpolation drifting over a long session.
const RUNNING_HEARTBEAT: Duration = Duration::from_secs(5);

pub const EVENT: &str = "focus://state";

pub fn spawn(app: AppHandle, state: Arc<AppState>) {
    thread::spawn(move || {
        // Seed with the current tick so the click that launched the app is not
        // replayed as fresh input on the first poll.
        let mut last_tick = idle::last_input_tick();
        let mut last_emit = Instant::now();

        loop {
            thread::sleep(POLL);

            let now_us = state.now_us();
            let mut changed = false;

            {
                let mut session = state.session.lock().unwrap();

                // Layer 1: system-wide. A tick that differs from the one we
                // last saw means new input somewhere on this machine. Compare
                // for inequality only — the tick wraps every ~49.7 days.
                if let Some(tick) = idle::last_input_tick() {
                    if Some(tick) != last_tick {
                        last_tick = Some(tick);
                        changed |= session.on_activity(now_us);
                    }
                }

                changed |= session.tick(now_us);
            }

            let snapshot = {
                let session = state.session.lock().unwrap();
                session.snapshot(state.now_us())
            };

            let due = match snapshot.state {
                State::Paused => last_emit.elapsed() >= PAUSED_EMIT,
                State::Running => last_emit.elapsed() >= RUNNING_HEARTBEAT,
                State::Idle => false,
            };

            if changed || due {
                last_emit = Instant::now();
                let _ = app.emit(EVENT, &snapshot);
            }
        }
    });
}
