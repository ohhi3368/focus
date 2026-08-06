/**
 * Layer 2 input detection: anything happening inside our own window.
 *
 * On Windows this duplicates the backend's system-wide poll and is harmless.
 * On iOS and Android — where no app is permitted to observe input aimed at
 * other apps — it is the only detection there is. Reporting unconditionally
 * keeps that difference entirely inside the Rust `idle` module.
 */

import { invoke } from "@tauri-apps/api/core";

/**
 * A single mouse sweep fires pointermove dozens of times. The backend only
 * needs to know that input happened, so collapsing bursts costs nothing:
 * 120ms is far below the 5s countdown it feeds.
 */
const THROTTLE_MS = 120;

const MOVES = ["pointermove", "pointerdown", "wheel", "touchstart"] as const;

export function watchActivity(): void {
  let lastReport = 0;

  const report = () => {
    const now = performance.now();
    if (now - lastReport < THROTTLE_MS) return;
    lastReport = now;
    void invoke("notify_activity");
  };

  for (const type of MOVES) {
    window.addEventListener(type, report, { passive: true });
  }

  // Keyboard input is not passive-safe to ignore, but we never preventDefault.
  window.addEventListener("keydown", report);

  // Leaving the app is itself a distraction, and on mobile it is the main one.
  // Report immediately rather than through the throttle.
  window.addEventListener("blur", () => {
    lastReport = 0;
    report();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") {
      lastReport = 0;
      report();
    }
  });
}
