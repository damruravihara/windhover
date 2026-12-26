import { api } from "./api";

const IDLE_MS = 30_000;

export function watchMailboxActivity() {
  let lastInput = performance.now();
  let idle = false;
  let timer = window.setTimeout(check, IDLE_MS);

  function setIdle(next: boolean) {
    idle = next;
    // Memory hints are optional and must never interrupt a mail action.
    void api.setMailboxIdle(next).catch(() => {});
  }

  function check() {
    const remaining = IDLE_MS - (performance.now() - lastInput);
    if (remaining > 0) {
      timer = window.setTimeout(check, remaining);
    } else {
      setIdle(true);
    }
  }

  // Keep one timeout during input bursts and no recurring timer while idle.
  function activity() {
    lastInput = performance.now();
    if (!idle) return;
    setIdle(false);
    timer = window.setTimeout(check, IDLE_MS);
  }

  const events = ["pointerdown", "keydown", "wheel", "input", "focus"];
  for (const event of events) window.addEventListener(event, activity, { capture: true, passive: true });
  return () => {
    window.clearTimeout(timer);
    for (const event of events) window.removeEventListener(event, activity, true);
    if (idle) setIdle(false);
  };
}
