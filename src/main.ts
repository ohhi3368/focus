import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

import "./styles.css";
import { watchActivity } from "./activity";
import {
  Clock,
  format,
  formatDuration,
  resultParts,
  type Snapshot,
  type StopResult,
} from "./clock";
import { Panel } from "./panel";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const shell = $("shell");
const clockEl = $("clock");
const clockMain = $("clock-main");
const clockMs = $("clock-ms");
const action = $<HTMLButtonElement>("action");
const lock = $<HTMLButtonElement>("lock");
const progressFill = $("progress-fill");
const taskInput = $<HTMLInputElement>("task");
const resultTime = $("result-time");
const resultCaption = $("result-caption");
const resultSr = $("result-sr");

/** Purely presentational: the backend is already idle while this is showing. */
let showingResult = false;

const clock = new Clock();
let latest: Snapshot | null = null;

function apply(snapshot: Snapshot): void {
  const previous = latest;
  latest = snapshot;
  clock.sync(snapshot);

  // Toggling the lock leaves the state on Paused, so this cannot live inside
  // the state-change branch below.
  lock.setAttribute("aria-pressed", String(snapshot.pause_locked));

  const stateChanged = previous?.state !== snapshot.state;
  if (stateChanged) {
    // Starting by hand gets the 600ms delay that decouples the fade from the
    // click; an automatic resume has already waited 5 seconds, so the causal
    // link the delay exists to break is long gone.
    if (snapshot.state === "running") {
      shell.dataset.resume = previous?.state === "paused" ? "auto" : "manual";
    }
    shell.dataset.state = snapshot.state;

    // Leave the label alone while running: it is mid-fade and a text swap
    // would flash. The result view owns the label while it is up.
    if (!showingResult) {
      if (snapshot.state === "idle") action.textContent = "시작";
      else if (snapshot.state === "paused") action.textContent = "종료";
    }

    // Only ever on a state change. An aria-live timer updating per frame
    // would make a screen reader unusable, which is why the element is
    // aria-live="off" and this label moves rarely.
    clockEl.setAttribute(
      "aria-label",
      `집중 시간 ${formatDuration(snapshot.elapsed_us)}, ` +
        { idle: "대기 중", running: "측정 중", paused: "일시정지" }[snapshot.state],
    );
  }

  panel.render(snapshot);
}

const panel = new Panel((open) => {
  void invoke<Snapshot>("set_panel_open", { open }).then(apply);
});

function frame(): void {
  const { elapsedUs, resumeProgress } = clock.read();
  const { main, frac } = format(elapsedUs);

  if (clockMain.textContent !== main) clockMain.textContent = main;

  // Always live. Skipping this while running looked like a broken clock during
  // the 4.2s fade, when the fractional digits are still plainly visible.
  clockMs.textContent = frac;

  if (clock.state === "paused") {
    progressFill.style.transform = `scaleX(${resumeProgress})`;
  }

  requestAnimationFrame(frame);
}

async function boot(): Promise<void> {
  // A frameless dark window has no business showing a text cursor or the
  // WebView's context menu.
  document.addEventListener("contextmenu", (e) => e.preventDefault());

  const startSession = async () => {
    apply(await invoke<Snapshot>("start", { task: taskInput.value }));
  };

  /**
   * The session is still alive on the backend — nothing was cleared, because
   * nothing was written. This only tells the user, and clears itself on the
   * next state change so it cannot linger as a stale warning.
   */
  const showSaveFailure = () => {
    const previous = action.textContent;
    action.textContent = "저장 실패 · 다시 시도";
    window.setTimeout(() => {
      if (action.textContent === "저장 실패 · 다시 시도") {
        action.textContent = previous;
      }
    }, 4000);
  };

  const dismissResult = () => {
    showingResult = false;
    delete shell.dataset.view;
    action.textContent = "시작";
    taskInput.focus();
  };

  action.addEventListener("click", async () => {
    if (showingResult) return dismissResult();

    if (clock.state === "idle") return startSession();

    let result: StopResult;
    try {
      result = await invoke<StopResult>("stop");
    } catch (err) {
      // The backend refused to persist, so it also left the session running.
      // Say so instead of freezing: 종료 stays live and can be pressed again.
      console.error("failed to save the session", err);
      showSaveFailure();
      return;
    }

    apply(result.snapshot);
    if (result.finished) {
      // textContent, not innerHTML — the task name is user input.
      const { time, caption, spoken } = resultParts(result.finished, result.discarded);
      resultTime.textContent = time;
      resultCaption.textContent = caption;
      resultSr.textContent = spoken;
      showingResult = true;
      shell.dataset.view = "result";
      action.textContent = "확인";
    }
  });

  taskInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && clock.state === "idle" && !showingResult) {
      e.preventDefault();
      void startSession();
    }
  });

  // Capture phase on purpose: the Panel registered its own Escape handler at
  // module load, so a bubble-phase listener here would run second and could
  // not stop the panel from opening underneath the result.
  document.addEventListener(
    "keydown",
    (e) => {
      if (e.key === "Escape" && showingResult) {
        e.preventDefault();
        e.stopPropagation();
        dismissResult();
      }
    },
    true,
  );

  lock.addEventListener("click", async () => {
    const locked = lock.getAttribute("aria-pressed") !== "true";
    apply(await invoke<Snapshot>("set_pause_lock", { locked }));
  });

  watchActivity();

  // Mobile has no window to quit — the OS owns the lifecycle there.
  shell.dataset.platform = (await invoke<boolean>("is_desktop")) ? "desktop" : "mobile";

  try {
    await listen<Snapshot>("focus://state", (event) => apply(event.payload));
    apply(await invoke<Snapshot>("snapshot"));
  } catch (err) {
    // Without this the app renders perfectly and the 시작 button simply does
    // nothing — the failure mode of a CSP that omits `connect-src ipc:`.
    // A dead button gives the user nothing to act on; a stated failure does.
    console.error("backend handshake failed", err);
    clockMain.textContent = "--:--";
    clockMs.textContent = "";
    action.textContent = "연결 실패";
    action.disabled = true;
    return;
  }

  requestAnimationFrame(frame);
}

void boot();
