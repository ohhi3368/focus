//! The frontend-facing API. Thin by design: every decision lives in
//! `session.rs`, every side effect in `store.rs`.

use std::sync::Arc;

use chrono::{SecondsFormat, Utc};
use tauri::{AppHandle, State};

use crate::session::Snapshot;
use crate::store::SessionRecord;
use crate::AppState;

fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// What the frontend needs after a session ends: the record, so it can show
/// the result, plus the (now idle) snapshot.
#[derive(serde::Serialize)]
pub struct StopResult {
    /// The session that just ended. `None` only if there was none to stop.
    /// Present even when `discarded`, so the result screen can still say
    /// how long it ran.
    finished: Option<SessionRecord>,
    /// Too short to keep — reported rather than silently dropped, because
    /// silence after pressing 종료 looks like a bug.
    discarded: bool,
    snapshot: Snapshot,
}

#[tauri::command]
pub fn start(task: String, state: State<'_, Arc<AppState>>) -> Snapshot {
    let now_us = state.now_us();
    let mut session = state.session.lock().unwrap();
    // Trimmed here rather than in the UI so every consumer — record, Discord,
    // result screen — sees the same value.
    session.start(now_us, now_iso(), task.trim().to_string());
    session.snapshot(now_us)
}

/// Persist first, clear second.
///
/// The lock is deliberately held across the file write. It stalls the input
/// poll for a few milliseconds once per session, which nothing can perceive,
/// and in exchange the session cannot be observed or mutated in the window
/// between "recorded" and "cleared".
#[tauri::command]
pub fn stop(state: State<'_, Arc<AppState>>) -> Result<StopResult, String> {
    let now_us = state.now_us();
    let mut session = state.session.lock().unwrap();

    let Some(outcome) = session.peek_outcome(now_us) else {
        return Ok(StopResult {
            finished: None,
            discarded: false,
            snapshot: session.snapshot(now_us),
        });
    };

    let record = SessionRecord {
        id: uuid::Uuid::new_v4().to_string(),
        task: outcome.task.clone(),
        started_at: outcome.started_at.clone(),
        ended_at: now_iso(),
        focus_us: outcome.focus_us,
        paused_us: outcome.paused_us,
        pause_count: outcome.pause_count,
        synced: false,
    };

    let discarded = !outcome.is_worth_recording();
    if !discarded {
        // On failure we return here with the session untouched, so the user
        // can fix whatever is wrong with the file and press 종료 again.
        state.store.append(record.clone())?;
    }

    session.reset();
    Ok(StopResult {
        finished: Some(record),
        discarded,
        snapshot: session.snapshot(now_us),
    })
}

/// Layer 2 detection: in-app input, reported by the DOM listeners.
///
/// Redundant with the OS poll on Windows and harmless there. On iOS and
/// Android, where no app may observe system-wide input, this is the only
/// source — which is why the frontend reports unconditionally rather than
/// asking the backend whether it is needed.
#[tauri::command]
pub fn notify_activity(state: State<'_, Arc<AppState>>) {
    let now_us = state.now_us();
    let mut session = state.session.lock().unwrap();
    session.on_activity(now_us);
}

#[tauri::command]
pub fn set_panel_open(open: bool, state: State<'_, Arc<AppState>>) -> Snapshot {
    let now_us = state.now_us();
    let mut session = state.session.lock().unwrap();
    session.set_panel_open(open, now_us);
    session.snapshot(now_us)
}

/// Pins the pause open so it survives five still seconds. See
/// `Session::set_pause_lock`.
#[tauri::command]
pub fn set_pause_lock(locked: bool, state: State<'_, Arc<AppState>>) -> Snapshot {
    let now_us = state.now_us();
    let mut session = state.session.lock().unwrap();
    session.set_pause_lock(locked, now_us);
    session.snapshot(now_us)
}

#[tauri::command]
pub fn snapshot(state: State<'_, Arc<AppState>>) -> Snapshot {
    let now_us = state.now_us();
    let session = state.session.lock().unwrap();
    session.snapshot(now_us)
}

/// Newest first — the records list shows the most recent session at the top.
#[tauri::command]
pub fn list_sessions(state: State<'_, Arc<AppState>>) -> Result<Vec<SessionRecord>, String> {
    let mut sessions = state.store.list()?;
    sessions.reverse();
    Ok(sessions)
}

/// The window is frameless, so the panel's 앱 종료 button is the only way out.
///
/// Meaningless on mobile, where the OS owns the app lifecycle — the frontend
/// hides the button there rather than offering something that does nothing.
#[tauri::command]
pub fn quit(app: AppHandle) {
    #[cfg(desktop)]
    app.exit(0);
    #[cfg(not(desktop))]
    let _ = app;
}

/// Lets the frontend drop desktop-only affordances without pulling in the OS
/// plugin just to read a platform name.
#[tauri::command]
pub fn is_desktop() -> bool {
    cfg!(desktop)
}
