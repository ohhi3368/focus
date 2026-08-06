//! Discord Rich Presence.
//!
//! Entirely optional and entirely non-fatal: Discord may not be running, may
//! be started or quit halfway through a session, and the user may never supply
//! an application id at all. None of those may disturb the timer, so this
//! lives on its own thread, owns its own reconnect loop, and never reports an
//! error upward.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use discord_rich_presence::activity::{Activity, Assets, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};

use crate::session::State;
use crate::AppState;

/// Discord application id, from https://discord.com/developers/applications.
///
/// Paste the "Application ID" from that page's General Information tab here.
/// The application's **name** is what Discord shows as the activity title, so
/// name it whatever should appear after "재생 중인 게임" / "Playing".
///
/// Left empty the whole feature stays dormant — no thread, no connection
/// attempts, no log noise.
const DISCORD_APP_ID: &str = "1534245579956162580";

/// Overrides the constant at runtime, so an id can be tried without rebuilding.
const APP_ID_ENV: &str = "FOCUS_DISCORD_APP_ID";

/// Art asset key from the application's Rich Presence → Art Assets page.
/// Must match the name the image was uploaded under, not the file name.
const LARGE_IMAGE: &str = "icon";

/// Discord truncates `details` and `state` at 128 bytes; a task name long
/// enough to hit that would be unreadable in the popup anyway.
const MAX_FIELD: usize = 128;

const POLL: Duration = Duration::from_secs(1);

/// Discord's RPC accepts roughly 5 updates per 20 seconds. Presence content
/// only changes on state transitions anyway, so a 5s floor costs nothing and
/// keeps a user tapping the mouse from spending the budget.
const MIN_UPDATE_INTERVAL: Duration = Duration::from_secs(5);

/// Discord not running is the normal case, not an error worth retrying hard.
const RECONNECT_BACKOFF: Duration = Duration::from_secs(30);

/// What the presence should currently say. Derived from the session, compared
/// against what was last pushed so identical states cost no IPC.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Presence {
    /// Nothing running — show no activity at all rather than "대기 중",
    /// which would park a permanent status on the user's profile.
    Hidden,
    /// Discord renders the elapsed counter itself from this start time, so a
    /// running session needs no periodic updates at all.
    Running { task: String, start_unix: i64 },
    Paused { task: String, elapsed_us: u64, locked: bool },
}

pub fn spawn(state: Arc<AppState>) {
    let app_id = std::env::var(APP_ID_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DISCORD_APP_ID.to_string());

    if app_id.trim().is_empty() {
        return;
    }

    thread::spawn(move || run(&state, &app_id));
}

fn run(state: &AppState, app_id: &str) {
    let mut client = DiscordIpcClient::new(app_id);
    let mut connected = false;
    let mut last_attempt: Option<Instant> = None;
    let mut shown: Option<Presence> = None;
    let mut last_push: Option<Instant> = None;

    loop {
        thread::sleep(POLL);

        if !connected {
            let due = last_attempt.is_none_or(|t| t.elapsed() >= RECONNECT_BACKOFF);
            if !due {
                continue;
            }
            last_attempt = Some(Instant::now());
            if client.connect().is_err() {
                continue;
            }
            connected = true;
            // A fresh connection shows nothing, so forget what we believed.
            shown = None;
        }

        let want = current(state);
        if shown.as_ref().is_some_and(|s| unchanged(s, &want)) {
            continue;
        }
        if last_push.is_some_and(|t| t.elapsed() < MIN_UPDATE_INTERVAL) {
            continue;
        }

        if apply(&mut client, &want) {
            shown = Some(want);
            last_push = Some(Instant::now());
        } else {
            // Discord went away mid-session. Drop the socket and let the
            // backoff bring it back if it returns.
            connected = false;
            shown = None;
            let _ = client.close();
        }
    }
}

/// `start_unix` is recomputed from two clocks that each advance a second per
/// second, so it jitters by a second either way. Treating that as a change
/// would push an update every few seconds for a session that is not changing.
fn unchanged(a: &Presence, b: &Presence) -> bool {
    match (a, b) {
        (
            Presence::Running { task: t1, start_unix: x },
            Presence::Running { task: t2, start_unix: y },
        ) => t1 == t2 && (x - y).abs() <= 2,
        _ => a == b,
    }
}

fn current(state: &AppState) -> Presence {
    let now_us = state.now_us();
    let snapshot = {
        let session = state.session.lock().unwrap();
        session.snapshot(now_us)
    };

    let task = clamp_field(&snapshot.task);

    match snapshot.state {
        State::Idle => Presence::Hidden,
        State::Running => {
            let now_unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            Presence::Running {
                task,
                // Elapsed excludes paused stretches, so Discord's counter
                // tracks focus time rather than wall time.
                start_unix: now_unix - (snapshot.elapsed_us / 1_000_000) as i64,
            }
        }
        State::Paused => Presence::Paused {
            task,
            elapsed_us: snapshot.elapsed_us,
            locked: snapshot.pause_locked,
        },
    }
}

/// Truncates on a character boundary — slicing bytes would panic on the very
/// Korean task names this is most likely to be handed.
fn clamp_field(text: &str) -> String {
    if text.len() <= MAX_FIELD {
        return text.to_string();
    }
    let end = (0..=MAX_FIELD)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(0);
    text[..end].trim_end().to_string()
}

fn base_activity<'a>() -> Activity<'a> {
    Activity::new().assets(Assets::new().large_image(LARGE_IMAGE).large_text("Focus"))
}

fn apply(client: &mut DiscordIpcClient, presence: &Presence) -> bool {
    match presence {
        Presence::Hidden => client.clear_activity().is_ok(),

        // With a task the name is the headline and "집중 중" the subtitle;
        // without one there is only the subtitle to promote.
        Presence::Running { task, start_unix } => {
            let activity = base_activity().timestamps(Timestamps::new().start(*start_unix));
            let activity = if task.is_empty() {
                activity.details("집중 중")
            } else {
                activity.details(task.as_str()).state("집중 중")
            };
            client.set_activity(activity).is_ok()
        }

        Presence::Paused { task, elapsed_us, locked } => {
            let label = if *locked { "일시정지 (고정)" } else { "일시정지" };
            let elapsed = human_duration(*elapsed_us);
            let line = if task.is_empty() {
                format!("집중 시간 {elapsed}")
            } else {
                format!("{label} · 집중 시간 {elapsed}")
            };
            let activity = base_activity();
            let activity = if task.is_empty() {
                activity.details(label).state(line.as_str())
            } else {
                activity.details(task.as_str()).state(line.as_str())
            };
            client.set_activity(activity).is_ok()
        }
    }
}

/// Mirrors `formatDuration` in src/clock.ts.
fn human_duration(us: u64) -> String {
    let total = us / 1_000_000;
    let (h, m, s) = (total / 3600, (total / 60) % 60, total % 60);
    if h > 0 {
        format!("{h}시간 {m:02}분")
    } else if m > 0 {
        format!("{m}분 {s:02}초")
    } else {
        format!("{s}초")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u64 = 1_000_000;

    #[test]
    fn durations_match_the_frontend_format() {
        assert_eq!(human_duration(45 * S), "45초");
        assert_eq!(human_duration(125 * S), "2분 05초");
        assert_eq!(human_duration(3_600 * S), "1시간 00분");
        assert_eq!(human_duration(3_733 * S), "1시간 02분");
    }

    fn running(start_unix: i64) -> Presence {
        Presence::Running { task: "수학 공부".into(), start_unix }
    }

    #[test]
    fn running_tolerates_clock_jitter_but_not_a_real_resume() {
        let a = running(1_000);
        assert!(unchanged(&a, &running(1_001)));
        assert!(unchanged(&a, &running(998)));
        // A pause of any real length shifts the start well past the tolerance.
        assert!(!unchanged(&a, &running(1_010)));
    }

    #[test]
    fn a_different_task_is_never_the_same_presence() {
        let a = running(1_000);
        let b = Presence::Running { task: "코딩".into(), start_unix: 1_000 };
        assert!(!unchanged(&a, &b));
    }

    /// Byte-slicing a Korean task name at a fixed offset would panic.
    #[test]
    fn long_multibyte_task_names_truncate_safely() {
        let long = "집중".repeat(200);
        let clamped = clamp_field(&long);
        assert!(clamped.len() <= MAX_FIELD);
        assert!(long.starts_with(&clamped));
        // Short names pass through untouched.
        assert_eq!(clamp_field("수학 공부"), "수학 공부");
        assert_eq!(clamp_field(""), "");
    }

    /// Live check against a running Discord. Ignored by default because it
    /// needs one — run with:
    ///     cargo test --lib -- --ignored --nocapture discord_accepts
    ///
    /// Worth having as a manual diagnostic because `DiscordIpcClient::connect`
    /// cannot tell you this: its `send_handshake` reads the reply and throws
    /// it away (there is a literal `TODO: Return an Err if the handshake is
    /// rejected` in the crate), so a wrong application id still "connects"
    /// and only fails later at `set_activity`. This does the handshake by
    /// hand and reads the frame Discord actually sent back.
    ///
    /// Deliberately sets no activity, so running it publishes nothing to the
    /// user's Discord profile.
    #[test]
    #[ignore = "requires a running Discord client"]
    fn discord_accepts_the_application_id() {
        use discord_rich_presence::DiscordIpc;
        use serde_json::json;

        let mut client = DiscordIpcClient::new(DISCORD_APP_ID);
        client
            .connect_ipc()
            .expect("no discord-ipc socket — is Discord running?");
        client
            .send(json!({ "v": 1, "client_id": DISCORD_APP_ID }), 0)
            .expect("failed to write handshake");

        let (opcode, payload) = client.recv().expect("no reply to the handshake");
        let _ = client.close();

        println!("opcode {opcode}: {payload}");

        // Opcode 2 is CLOSE: Discord rejected us, and `payload.message` says
        // why (typically "Invalid client ID").
        assert_ne!(
            opcode, 2,
            "Discord rejected application id {DISCORD_APP_ID}: {payload}"
        );
        assert_eq!(
            payload["evt"], "READY",
            "unexpected handshake reply: {payload}"
        );
    }

    #[test]
    fn other_states_compare_exactly() {
        let paused = Presence::Paused {
            task: "수학 공부".into(),
            elapsed_us: 10 * S,
            locked: false,
        };
        assert!(unchanged(&paused, &paused.clone()));
        assert!(!unchanged(
            &paused,
            &Presence::Paused { task: "수학 공부".into(), elapsed_us: 10 * S, locked: true }
        ));
        assert!(!unchanged(&paused, &Presence::Hidden));
        assert!(!unchanged(&paused, &running(0)));
    }
}
