//! Focus session state machine.
//!
//! Deliberately free of any clock, OS or Tauri dependency: every method takes
//! `now_us` (monotonic microseconds) from the caller. That is what makes the
//! whole thing unit-testable without sleeping, which matters because the
//! behaviour we care about most is spread over 5-second windows.

use serde::Serialize;

/// How long the user must stay still before the timer resumes on its own.
pub const RESUME_AFTER_MS: u64 = 5_000;

/// Grace window after entering `Running` during which input does not pause.
///
/// Pressing 시작 is itself a user action, and withdrawing your hand from the
/// mouse afterwards produces a second or so of movement. Without this window
/// the timer pauses the instant it starts, flashes the 종료 button, and only
/// settles 5 seconds later. The grace covers the physical start ritual and
/// nothing more — real distraction takes longer than this to arrive.
pub const START_GRACE_MS: u64 = 1_200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Idle,
    Running,
    Paused,
}

/// What a finished session yields. The caller decorates this with an id,
/// an end timestamp and the sync flag — those need a real clock and RNG,
/// which this module intentionally does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOutcome {
    pub started_at: String,
    pub task: String,
    pub focus_us: u64,
    pub paused_us: u64,
    pub pause_count: u32,
}

/// Below this a session is treated as a misfire and never written.
///
/// Pressing 시작 and immediately 종료 is easy to do by accident, and those
/// one-second rows are pure noise in the history. Discarding them beats
/// building a delete button for cleaning up after the fact.
pub const MIN_RECORDED_US: u64 = 30 * 1_000_000;

impl SessionOutcome {
    pub fn is_worth_recording(&self) -> bool {
        self.focus_us >= MIN_RECORDED_US
    }
}

/// Everything the UI needs for one frame.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub state: State,
    /// What the user said they are working on. Empty when they skipped it.
    pub task: String,
    pub elapsed_us: u64,
    /// Milliseconds since the last observed user input. Drives the resume
    /// progress line directly, so the line can never disagree with the timer.
    pub idle_ms: u64,
    pub resume_after_ms: u64,
    pub pause_count: u32,
    pub panel_open: bool,
    pub pause_locked: bool,
    /// Bumped on every state change so the frontend can drop stale events.
    pub seq: u64,
}

#[derive(Debug)]
pub struct Session {
    state: State,
    /// Focus time banked from completed running legs.
    accumulated_us: u64,
    /// Start of the current running leg, if any.
    run_anchor_us: u64,
    /// When the current `Running` leg began — start of the grace window.
    running_since_us: u64,
    /// Monotonic time of the most recent user input.
    last_activity_us: u64,
    paused_at_us: u64,
    paused_total_us: u64,
    pause_count: u32,
    panel_open: bool,
    /// User has pinned the pause open. See `set_pause_lock`.
    pause_locked: bool,
    started_at: Option<String>,
    task: String,
    seq: u64,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            accumulated_us: 0,
            run_anchor_us: 0,
            running_since_us: 0,
            last_activity_us: 0,
            paused_at_us: 0,
            paused_total_us: 0,
            pause_count: 0,
            panel_open: false,
            pause_locked: false,
            started_at: None,
            task: String::new(),
            seq: 0,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn panel_open(&self) -> bool {
        self.panel_open
    }

    /// Focus time so far, excluding every paused stretch.
    pub fn elapsed_us(&self, now_us: u64) -> u64 {
        match self.state {
            State::Running => self.accumulated_us + now_us.saturating_sub(self.run_anchor_us),
            _ => self.accumulated_us,
        }
    }

    /// `started_at` is an ISO-8601 wall-clock string supplied by the caller;
    /// the machine only stores it for the eventual record. `task` is what the
    /// user typed before starting, and may be empty.
    pub fn start(&mut self, now_us: u64, started_at: String, task: String) -> bool {
        if self.state != State::Idle {
            return false;
        }
        self.task = task;
        self.accumulated_us = 0;
        self.paused_total_us = 0;
        self.pause_count = 0;
        self.run_anchor_us = now_us;
        self.running_since_us = now_us;
        self.last_activity_us = now_us;
        self.pause_locked = false;
        self.started_at = Some(started_at);
        self.state = State::Running;
        self.seq += 1;
        true
    }

    /// A user input was observed. Returns true if the state changed.
    ///
    /// Both detection layers funnel here: the Windows `GetLastInputInfo` poll
    /// and the in-app DOM listeners. Neither needs to know about the other.
    pub fn on_activity(&mut self, now_us: u64) -> bool {
        match self.state {
            // Nothing to disturb.
            State::Idle => false,

            State::Running => {
                let in_grace =
                    now_us.saturating_sub(self.running_since_us) < START_GRACE_MS * 1_000;
                if in_grace {
                    // Still part of the start ritual. Do not even record it as
                    // activity, or the 5s countdown would begin from here.
                    return false;
                }
                self.accumulated_us += now_us.saturating_sub(self.run_anchor_us);
                self.paused_at_us = now_us;
                self.last_activity_us = now_us;
                self.pause_count += 1;
                self.state = State::Paused;
                self.seq += 1;
                true
            }

            State::Paused => {
                // Restarts the 5s countdown. Not a state change.
                self.last_activity_us = now_us;
                false
            }
        }
    }

    /// Whether anything is currently holding the pause open.
    fn resume_inhibited(&self) -> bool {
        self.panel_open || self.pause_locked
    }

    /// Advances time. Returns true if the state changed.
    pub fn tick(&mut self, now_us: u64) -> bool {
        if self.state != State::Paused || self.resume_inhibited() {
            return false;
        }
        if now_us.saturating_sub(self.last_activity_us) < RESUME_AFTER_MS * 1_000 {
            return false;
        }
        self.paused_total_us += now_us.saturating_sub(self.paused_at_us);
        self.run_anchor_us = now_us;
        self.running_since_us = now_us;
        self.state = State::Running;
        self.seq += 1;
        true
    }

    /// While the panel is open the auto-resume is suppressed.
    ///
    /// Reading the records list produces no mouse movement, so the OS reports
    /// the machine as idle and the timer would resume — then fade the whole UI
    /// out from under the user four seconds later. Closing the panel restarts
    /// the countdown from zero rather than resuming from a stale value.
    pub fn set_panel_open(&mut self, open: bool, now_us: u64) {
        if self.panel_open == open {
            return;
        }
        self.panel_open = open;
        if !open {
            self.last_activity_us = now_us;
        }
        self.seq += 1;
    }

    /// Pins the pause open until the user releases it.
    ///
    /// Auto-resume assumes that no input means the user went back to focusing.
    /// That is wrong when the distraction itself needs no input — reading
    /// something on screen, watching a video, talking to someone. Without a
    /// way to hold the pause, those minutes get counted as focus.
    ///
    /// Releasing the lock restarts the countdown from zero rather than
    /// resuming instantly, so the user gets the usual 5 seconds to settle.
    pub fn set_pause_lock(&mut self, locked: bool, now_us: u64) {
        if self.pause_locked == locked {
            return;
        }
        self.pause_locked = locked;
        if !locked {
            self.last_activity_us = now_us;
        }
        self.seq += 1;
    }

    /// What ending the session right now would yield — **without ending it**.
    ///
    /// Split from `reset` on purpose. Ending a session has to persist it, and
    /// persisting can fail (locked file, hand-edited JSON). If the machine
    /// were cleared first, a failed write would destroy hours of someone's
    /// day with nothing left to retry from. So the caller reads the outcome,
    /// writes it, and only then calls `reset`.
    pub fn peek_outcome(&self, now_us: u64) -> Option<SessionOutcome> {
        if self.state == State::Idle {
            return None;
        }
        Some(SessionOutcome {
            started_at: self.started_at.clone().unwrap_or_default(),
            task: self.task.clone(),
            focus_us: self.elapsed_us(now_us),
            paused_us: match self.state {
                State::Paused => self.paused_total_us + now_us.saturating_sub(self.paused_at_us),
                _ => self.paused_total_us,
            },
            pause_count: self.pause_count,
        })
    }

    /// Returns to idle. Only the panel flag survives, because that reflects
    /// what is on screen rather than anything about the session.
    pub fn reset(&mut self) {
        let panel_open = self.panel_open;
        let seq = self.seq + 1;
        *self = Session::new();
        self.panel_open = panel_open;
        self.seq = seq;
    }

    pub fn snapshot(&self, now_us: u64) -> Snapshot {
        // Zero whenever no countdown is actually running, so the progress line
        // cannot show time ticking toward a resume that will not happen.
        let idle_ms = match self.state {
            State::Paused if !self.resume_inhibited() => {
                now_us.saturating_sub(self.last_activity_us) / 1_000
            }
            _ => 0,
        };
        Snapshot {
            state: self.state,
            task: self.task.clone(),
            elapsed_us: self.elapsed_us(now_us),
            idle_ms,
            resume_after_ms: RESUME_AFTER_MS,
            pause_count: self.pause_count,
            panel_open: self.panel_open,
            pause_locked: self.pause_locked,
            seq: self.seq,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000;
    const S: u64 = 1_000_000;

    fn started() -> String {
        "2026-08-04T12:00:00.000Z".to_string()
    }

    /// Start, then let time pass with nobody touching anything.
    fn running_session() -> Session {
        let mut s = Session::new();
        s.start(0, started(), "수학 공부".into());
        s
    }

    #[test]
    fn starts_from_idle_only() {
        let mut s = Session::new();
        assert!(s.start(0, started(), "수학 공부".into()));
        assert_eq!(s.state(), State::Running);
        assert_eq!(s.snapshot(0).task, "수학 공부");
        // A second start must not reset an in-flight session, nor its task.
        assert!(!s.start(5 * S, started(), "딴짓".into()));
        assert_eq!(s.snapshot(5 * S).task, "수학 공부");
    }

    #[test]
    fn accumulates_while_running() {
        let s = running_session();
        assert_eq!(s.elapsed_us(10 * S), 10 * S);
    }

    #[test]
    fn activity_while_idle_is_ignored() {
        let mut s = Session::new();
        assert!(!s.on_activity(1 * S));
        assert_eq!(s.state(), State::Idle);
    }

    /// The trap the whole design hinges on: clicking 시작 is itself input,
    /// and so is taking your hand off the mouse afterwards.
    #[test]
    fn start_ritual_does_not_pause() {
        let mut s = running_session();
        assert!(!s.on_activity(50 * MS));
        assert!(!s.on_activity(900 * MS));
        assert!(!s.on_activity(START_GRACE_MS * MS - 1));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn input_after_grace_pauses_and_freezes_time() {
        let mut s = running_session();
        assert!(s.on_activity(3 * S));
        assert_eq!(s.state(), State::Paused);
        assert_eq!(s.elapsed_us(3 * S), 3 * S);
        // Time must not move while paused, however long we wait.
        assert_eq!(s.elapsed_us(90 * S), 3 * S);
        assert_eq!(s.snapshot(3 * S).pause_count, 1);
    }

    #[test]
    fn grace_does_not_apply_to_a_second_distraction() {
        let mut s = running_session();
        s.on_activity(3 * S); // paused
        s.tick(8 * S); // resumed at 8s
        assert_eq!(s.state(), State::Running);
        // Immediately after an auto-resume the grace applies again...
        assert!(!s.on_activity(8 * S + 500 * MS));
        // ...but not once it has elapsed.
        assert!(s.on_activity(10 * S));
        assert_eq!(s.state(), State::Paused);
    }

    #[test]
    fn resumes_only_after_five_still_seconds() {
        let mut s = running_session();
        s.on_activity(3 * S);

        assert!(!s.tick(3 * S + 4_999 * MS));
        assert_eq!(s.state(), State::Paused);

        assert!(s.tick(8 * S));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn further_input_restarts_the_countdown() {
        let mut s = running_session();
        s.on_activity(3 * S);

        // Four seconds in, the user jiggles the mouse again.
        assert!(!s.on_activity(7 * S));
        // What would have been the original 5s mark must not resume.
        assert!(!s.tick(8 * S));
        assert_eq!(s.state(), State::Paused);
        // Five seconds from the *latest* input does.
        assert!(s.tick(12 * S));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn elapsed_excludes_the_paused_stretch() {
        let mut s = running_session();
        s.on_activity(3 * S); // 3s banked
        s.tick(8 * S); // 5s pause skipped
        // 2 more seconds of focus.
        assert_eq!(s.elapsed_us(10 * S), 5 * S);
    }

    #[test]
    fn open_panel_suppresses_auto_resume() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_panel_open(true, 3 * S);

        // Reading the records list produces no input; without the suppression
        // the UI would fade out under the user's eyes.
        assert!(!s.tick(30 * S));
        assert_eq!(s.state(), State::Paused);
    }

    #[test]
    fn closing_panel_restarts_the_countdown_from_zero() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_panel_open(true, 3 * S);
        s.set_panel_open(false, 30 * S);

        // Not 5s after the original input — 5s after the close.
        assert!(!s.tick(34 * S));
        assert!(s.tick(35 * S));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn pause_lock_holds_the_pause_indefinitely() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_pause_lock(true, 3 * S);

        // The distraction needs no input — reading, watching, talking — so the
        // OS reports the machine idle and the timer would otherwise resume.
        assert!(!s.tick(30 * S));
        assert!(!s.tick(60 * 60 * S));
        assert_eq!(s.state(), State::Paused);
        assert_eq!(s.elapsed_us(60 * 60 * S), 3 * S);
    }

    #[test]
    fn releasing_the_lock_restarts_the_countdown() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_pause_lock(true, 3 * S);
        s.set_pause_lock(false, 40 * S);

        // Not instant, and not 5s from the original input — 5s from release.
        assert!(!s.tick(44 * S));
        assert!(s.tick(45 * S));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn lock_and_panel_are_independent_holds() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_pause_lock(true, 3 * S);
        s.set_panel_open(true, 3 * S);

        // Closing the panel must not resume while the lock is still on.
        s.set_panel_open(false, 10 * S);
        assert!(!s.tick(30 * S));
        assert_eq!(s.state(), State::Paused);

        s.set_pause_lock(false, 30 * S);
        assert!(s.tick(35 * S));
        assert_eq!(s.state(), State::Running);
    }

    #[test]
    fn locked_pause_reports_no_countdown() {
        let mut s = running_session();
        s.on_activity(3 * S);
        assert_eq!(s.snapshot(5 * S).idle_ms, 2_000);

        s.set_pause_lock(true, 5 * S);
        // A progress line fed by this must not creep toward a resume that
        // is never going to happen.
        assert_eq!(s.snapshot(20 * S).idle_ms, 0);
        assert!(s.snapshot(20 * S).pause_locked);
    }

    #[test]
    fn a_new_session_never_starts_locked() {
        let mut s = running_session();
        s.on_activity(3 * S);
        s.set_pause_lock(true, 3 * S);
        s.reset();

        s.start(10 * S, started(), String::new());
        assert!(!s.snapshot(10 * S).pause_locked);
        s.on_activity(20 * S);
        assert!(s.tick(25 * S), "a stale lock would strand the new session");
    }

    #[test]
    fn stop_from_running_reports_focus_time() {
        let mut s = running_session();
        let out = s.peek_outcome(42 * S).expect("running session yields an outcome");
        assert_eq!(out.focus_us, 42 * S);
        assert_eq!(out.paused_us, 0);
        assert_eq!(out.pause_count, 0);
        assert_eq!(out.started_at, started());
        assert_eq!(out.task, "수학 공부");

        s.reset();
        assert_eq!(s.state(), State::Idle);
        // The task belongs to the finished session, not to the next one.
        assert_eq!(s.snapshot(42 * S).task, "");
    }

    /// The whole point of the split: reading the outcome must leave the
    /// session running, so a failed write can be retried.
    #[test]
    fn peeking_does_not_end_the_session() {
        let mut s = running_session();
        let first = s.peek_outcome(42 * S).expect("outcome");
        assert_eq!(s.state(), State::Running);

        // Still running, still accumulating, still reporting the same task.
        assert_eq!(s.elapsed_us(50 * S), 50 * S);
        let second = s.peek_outcome(50 * S).expect("outcome");
        assert_eq!(second.task, first.task);
        assert_eq!(second.focus_us, 50 * S);

        s.reset();
        assert_eq!(s.state(), State::Idle);
    }

    #[test]
    fn stop_from_paused_counts_the_open_pause() {
        let mut s = running_session();
        s.on_activity(10 * S); // 10s focus, pause opens
        let out = s.peek_outcome(13 * S).expect("paused session yields an outcome");
        assert_eq!(out.focus_us, 10 * S);
        assert_eq!(out.paused_us, 3 * S);
        assert_eq!(out.pause_count, 1);

        // Peeking must not close the pause either.
        assert_eq!(s.state(), State::Paused);
        assert_eq!(s.peek_outcome(20 * S).unwrap().paused_us, 10 * S);
    }

    #[test]
    fn stop_totals_multiple_pauses() {
        let mut s = running_session();
        s.on_activity(10 * S); //  0..10 focus
        s.tick(15 * S); // 10..15 paused
        s.on_activity(25 * S); // 15..25 focus
        s.tick(30 * S); // 25..30 paused
        let out = s.peek_outcome(40 * S).expect("outcome"); // 30..40 focus

        assert_eq!(out.focus_us, 30 * S);
        assert_eq!(out.paused_us, 10 * S);
        assert_eq!(out.pause_count, 2);
    }

    #[test]
    fn stop_from_idle_yields_nothing() {
        let s = Session::new();
        assert!(s.peek_outcome(5 * S).is_none());
    }

    #[test]
    fn misfires_are_not_worth_recording() {
        let mut s = running_session();

        // Pressed 시작 then 종료 straight away.
        assert!(!s.peek_outcome(2 * S).unwrap().is_worth_recording());
        assert!(!s.peek_outcome(29 * S).unwrap().is_worth_recording());
        assert!(s.peek_outcome(30 * S).unwrap().is_worth_recording());

        // Paused time does not count toward the threshold — only focus does.
        s.on_activity(10 * S);
        let out = s.peek_outcome(10 * 60 * S).unwrap();
        assert_eq!(out.focus_us, 10 * S);
        assert!(out.paused_us > MIN_RECORDED_US);
        assert!(!out.is_worth_recording());
    }

    #[test]
    fn snapshot_idle_ms_drives_the_progress_line() {
        let mut s = running_session();
        s.on_activity(3 * S);
        assert_eq!(s.snapshot(3 * S).idle_ms, 0);
        assert_eq!(s.snapshot(5 * S).idle_ms, 2_000);
        // Running sessions have no countdown to show.
        s.tick(8 * S);
        assert_eq!(s.snapshot(9 * S).idle_ms, 0);
    }

    #[test]
    fn seq_advances_on_every_state_change() {
        let mut s = Session::new();
        let a = s.snapshot(0).seq;
        s.start(0, started(), "수학 공부".into());
        let b = s.snapshot(0).seq;
        s.on_activity(3 * S);
        let c = s.snapshot(3 * S).seq;
        s.tick(8 * S);
        let d = s.snapshot(8 * S).seq;
        assert!(a < b && b < c && c < d);
    }

    #[test]
    fn a_fresh_session_starts_clean_after_stop() {
        let mut s = running_session();
        s.on_activity(10 * S);
        s.reset();

        s.start(20 * S, started(), "다음 작업".into());
        assert_eq!(s.elapsed_us(25 * S), 5 * S);
        assert_eq!(s.snapshot(25 * S).pause_count, 0);
        assert_eq!(s.snapshot(25 * S).task, "다음 작업");
    }
}
