/** Hamburger panel: 집중 / 기록 tabs. */

import { invoke } from "@tauri-apps/api/core";
import {
  formatDuration,
  formatWhen,
  totals,
  type SessionRecord,
  type Snapshot,
} from "./clock";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

/**
 * Task names are typed by the user and end up inside innerHTML below. In a
 * desktop webview an unescaped one is not a defaced page, it is script running
 * with the app's own privileges.
 */
const escapeHtml = (text: string) =>
  text.replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!,
  );

/** Focusable elements inside the panel, for the focus trap. */
const focusables = (root: HTMLElement) =>
  Array.from(
    root.querySelectorAll<HTMLElement>("button:not([disabled])"),
  ).filter((el) => el.offsetParent !== null);

export class Panel {
  private readonly shell = $("shell");
  private readonly panel = $("panel");
  private readonly hamburger = $<HTMLButtonElement>("hamburger");
  private readonly records = $("records");
  private readonly summary = $<HTMLDListElement>("current-summary");
  private readonly tabs = [$<HTMLButtonElement>("tab-focus"), $<HTMLButtonElement>("tab-records")];
  private readonly panels = [$("tabpanel-focus"), $("tabpanel-records")];

  private open = false;
  private lastSummary = "";

  constructor(private readonly onToggle: (open: boolean) => void) {
    this.hamburger.addEventListener("click", () => this.toggle());
    $("quit").addEventListener("click", () => void invoke("quit"));

    this.tabs.forEach((tab, i) => tab.addEventListener("click", () => this.selectTab(i)));

    // Clicking away closes. No dimmed overlay — a scrim would be one more
    // thing pulling the eye.
    this.shell.addEventListener("pointerdown", (e) => {
      if (!this.open) return;
      const t = e.target as Node;
      if (!this.panel.contains(t) && !this.hamburger.contains(t)) this.toggle(false);
    });

    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        e.preventDefault();
        this.toggle(!this.open);
      } else if (e.key === "Tab" && this.open) {
        this.trapFocus(e);
      }
    });
  }

  isOpen(): boolean {
    return this.open;
  }

  toggle(next = !this.open): void {
    if (next === this.open) return;
    this.open = next;

    this.shell.dataset.panel = next ? "open" : "closed";
    this.hamburger.setAttribute("aria-expanded", String(next));

    if (next) {
      void this.loadRecords();
      focusables(this.panel)[0]?.focus();
    } else {
      this.hamburger.focus();
    }

    this.onToggle(next);
  }

  /** Reflects the live session into the 집중 tab. */
  render(snapshot: Snapshot | null): void {
    if (!this.open) return;

    const rows: Array<[string, string]> =
      !snapshot || snapshot.state === "idle"
        ? [["상태", "대기 중"]]
        : [
            ...(snapshot.task ? ([["작업", snapshot.task]] as Array<[string, string]>) : []),
            ["상태", snapshot.state === "running" ? "측정 중" : "일시정지"],
            ["집중 시간", formatDuration(snapshot.elapsed_us)],
            ["일시정지", `${snapshot.pause_count}회`],
          ];

    const html = rows
      .map(
        ([k, v]) =>
          `<div class="row"><dt>${k}</dt><dd>${escapeHtml(v)}</dd></div>`,
      )
      .join("");

    // The backend emits every 100ms while paused, and an open panel is always
    // a paused one — so these values never actually change while visible.
    // Reassigning innerHTML regardless tore the rows down and rebuilt them ten
    // times a second, which read as the panel twitching.
    if (html === this.lastSummary) return;
    this.lastSummary = html;
    this.summary.innerHTML = html;
  }

  private selectTab(index: number): void {
    this.tabs.forEach((tab, i) => {
      tab.classList.toggle("is-active", i === index);
      tab.setAttribute("aria-selected", String(i === index));
    });
    this.panels.forEach((p, i) => {
      p.classList.toggle("is-active", i === index);
      p.hidden = i !== index;
    });
    if (index === 1) void this.loadRecords();
  }

  private async loadRecords(): Promise<void> {
    let sessions: SessionRecord[];
    try {
      sessions = await invoke<SessionRecord[]>("list_sessions");
    } catch {
      // No retry button: reopening the panel retries on its own.
      this.records.innerHTML = `<p class="empty">기록을 불러올 수 없습니다</p>`;
      return;
    }

    if (sessions.length === 0) {
      this.records.innerHTML = `<p class="empty">아직 기록이 없습니다</p>`;
      return;
    }

    // Computed here rather than in Rust: the totals depend on the *viewer's*
    // local midnight, and the records already carry everything needed.
    const { today, week } = totals(sessions);
    const summary =
      `<div class="totals">` +
      `<div class="total"><span>오늘</span><b>${formatDuration(today)}</b></div>` +
      `<div class="total"><span>이번 주</span><b>${formatDuration(week)}</b></div>` +
      `</div>`;

    this.records.innerHTML = summary + sessions
      .map((s) => {
        const task = s.task
          ? `<span class="task">${escapeHtml(s.task)}</span>`
          : "";
        return (
          `<div class="record">` +
          `<div class="meta">${task}` +
          `<span class="when">${formatWhen(s.started_at)}</span></div>` +
          `<span class="dur">${formatDuration(s.focus_us)}</span>` +
          `</div>`
        );
      })
      .join("");
  }

  private trapFocus(e: KeyboardEvent): void {
    const items = focusables(this.panel);
    if (items.length === 0) return;

    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;

    if (e.shiftKey && active === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && active === last) {
      e.preventDefault();
      first.focus();
    }
  }
}
