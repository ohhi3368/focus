mod commands;
mod idle;
mod monitor;
#[cfg(desktop)]
mod presence;
mod session;
mod store;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use tauri::Manager;

use session::Session;
use store::{JsonStore, SessionStore};

pub struct AppState {
    pub session: Mutex<Session>,
    /// Monotonic origin. `Instant` is immune to the system clock being moved —
    /// an NTP correction or a DST change mid-session must not add or remove
    /// focus time.
    base: Instant,
    pub store: Box<dyn SessionStore>,
}

impl AppState {
    pub fn now_us(&self) -> u64 {
        self.base.elapsed().as_micros() as u64
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let state = Arc::new(AppState {
                session: Mutex::new(Session::new()),
                base: Instant::now(),
                store: Box::new(JsonStore::new(dir.join("sessions.json"))),
            });

            monitor::spawn(app.handle().clone(), Arc::clone(&state));
            // No-op unless a Discord application id has been configured, and
            // absent entirely on mobile.
            #[cfg(desktop)]
            presence::spawn(Arc::clone(&state));
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::start,
            commands::stop,
            commands::notify_activity,
            commands::set_panel_open,
            commands::set_pause_lock,
            commands::snapshot,
            commands::list_sessions,
            commands::quit,
            commands::is_desktop,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
