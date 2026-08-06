/**
 * Display clock.
 *
 * The backend owns the truth; this only interpolates between the snapshots it
 * sends so the digits move at screen refresh rate instead of at IPC rate.
 * Every incoming snapshot re-anchors the interpolation, so drift can never
 * accumulate across a long session.
 */

export type State = "idle" | "running" | "paused";

export interface SessionRecord {
  id: string;
  task: string;
  started_at: string;
  ended_at: string;
  focus_us: number;
  paused_us: number;
  pause_count: number;
  synced: boolean;
}

export interface StopResult {
  /** Null only if there was no session to stop. */
  finished: SessionRecord | null;
  /** Ran for less than the minimum, so it was not written to the history. */
  discarded: boolean;
  snapshot: Snapshot;
}

export interface Snapshot {
  state: State;
  task: string;
  elapsed_us: number;
  idle_ms: number;
  resume_after_ms: number;
  pause_count: number;
  panel_open: boolean;
  pause_locked: boolean;
  seq: number;
}

export interface Frame {
  elapsedUs: number;
  /** 0 → 1 progress toward the automatic resume. */
  resumeProgress: number;
}

export class Clock {
  private snapshot: Snapshot | null = null;
  private anchorMs = 0;

  /** Re-anchor to a fresh snapshot from the backend. */
  sync(snapshot: Snapshot): void {
    this.snapshot = snapshot;
    this.anchorMs = performance.now();
  }

  get state(): State {
    return this.snapshot?.state ?? "idle";
  }

  get panelOpen(): boolean {
    return this.snapshot?.panel_open ?? false;
  }

  get pauseCount(): number {
    return this.snapshot?.pause_count ?? 0;
  }

  /** Interpolated values for the current animation frame. */
  read(): Frame {
    const s = this.snapshot;
    if (!s) return { elapsedUs: 0, resumeProgress: 0 };

    const sinceSyncMs = performance.now() - this.anchorMs;

    // Only a running timer advances. While paused the elapsed value is frozen
    // and it is the countdown that moves.
    const elapsedUs =
      s.state === "running" ? s.elapsed_us + sinceSyncMs * 1000 : s.elapsed_us;

    // Both an open panel and a pinned pause suspend the auto-resume, so the
    // countdown must not keep creeping toward one that will never fire.
    let resumeProgress = 0;
    if (s.state === "paused" && !s.panel_open && !s.pause_locked) {
      const idleMs = s.idle_ms + sinceSyncMs;
      resumeProgress = Math.min(idleMs / s.resume_after_ms, 1);
    }

    return { elapsedUs, resumeProgress };
  }
}

const pad = (n: number, width: number) => String(n).padStart(width, "0");

/**
 * Splits into the part that is always shown and the fractional part that is
 * hidden while running.
 *
 * The plan calls for microsecond precision. Rendering six fractional digits at
 * 60fps would make the fastest-changing thing on screen the single most
 * eye-catching element, which is exactly what this app exists to avoid — so
 * the display stops at milliseconds while the stored record keeps full
 * microsecond resolution. Widen `frac` here if that trade is ever revisited.
 */
export function format(elapsedUs: number): { main: string; frac: string } {
  const totalMs = Math.floor(elapsedUs / 1000);
  const ms = totalMs % 1000;
  const totalSec = Math.floor(totalMs / 1000);
  const s = totalSec % 60;
  const m = Math.floor(totalSec / 60) % 60;
  const h = Math.floor(totalSec / 3600);

  const main = h > 0 ? `${h}:${pad(m, 2)}:${pad(s, 2)}` : `${pad(m, 2)}:${pad(s, 2)}`;
  return { main, frac: `.${pad(ms, 3)}` };
}

/** Human-readable duration for the records list. */
export function formatDuration(elapsedUs: number): string {
  const totalSec = Math.floor(elapsedUs / 1_000_000);
  const s = totalSec % 60;
  const m = Math.floor(totalSec / 60) % 60;
  const h = Math.floor(totalSec / 3600);

  if (h > 0) return `${h}시간 ${pad(m, 2)}분`;
  if (m > 0) return `${m}분 ${pad(s, 2)}초`;
  return `${s}초`;
}

/**
 * The end-of-session summary, split so the duration can be set in the clock's
 * own typeface while the sentence stays quiet beneath it.
 *
 * `spoken` is what a screen reader gets: `2:08:01` announced as digits would
 * be heard as a time of day, not as two hours and eight minutes.
 */
export function resultParts(
  record: SessionRecord,
  discarded = false,
): { time: string; caption: string; spoken: string } {
  const { main } = format(record.focus_us);
  const spent = formatDuration(record.focus_us);

  if (discarded) {
    const why = "30초 미만이라 기록하지 않았습니다";
    return { time: main, caption: why, spoken: `${spent}, ${why}` };
  }

  const tail = record.task ? `${record.task}에 몰두했습니다` : "집중했습니다";
  return {
    time: main,
    caption: `동안 ${tail}`,
    spoken: `${spent} 동안 ${tail}`,
  };
}

/**
 * Focus totals for today and the current week, in local time.
 *
 * The week starts Monday — a focus history is read against a work week, and
 * a Sunday boundary would split most people's week down the middle.
 */
export function totals(records: SessionRecord[]): { today: number; week: number } {
  const now = new Date();

  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  // getDay() is 0 for Sunday, which is 6 days into a Monday-based week.
  const daysSinceMonday = (now.getDay() + 6) % 7;
  const weekStart = new Date(midnight);
  weekStart.setDate(midnight.getDate() - daysSinceMonday);

  let today = 0;
  let week = 0;
  for (const r of records) {
    const at = new Date(r.started_at);
    if (Number.isNaN(at.getTime())) continue;
    if (at >= weekStart) week += r.focus_us;
    if (at >= midnight) today += r.focus_us;
  }
  return { today, week };
}

const WEEKDAYS = ["일", "월", "화", "수", "목", "금", "토"];

/** `8월 4일 화 · 14:32` */
export function formatWhen(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return (
    `${d.getMonth() + 1}월 ${d.getDate()}일 ${WEEKDAYS[d.getDay()]}` +
    ` · ${pad(d.getHours(), 2)}:${pad(d.getMinutes(), 2)}`
  );
}
