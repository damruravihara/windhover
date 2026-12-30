import assert from "node:assert/strict";
import test from "node:test";
import { checkReport } from "./bench-checks.mjs";

const core = {
  suite: "core", profile: "release", syncMessages: 200, attachmentBytes: 9437184,
  syncPeakMiB: 20, attachmentPeakMiB: 42, attachmentRetainedMiB: 2,
};

const desktop = {
  suite: "desktop", profile: "release", theme: "glass", messages: 100000,
  freshProfileSignInMs: 800, inboxReloadMs: 400, medianClickToHeadingMs: 100,
  medianSearchToRowMs: 160, idleCpuPercent: 0.1, minimizedIdleCpuPercent: 0,
  privateWorkingSetMiB: 220, minimizedPrivateWorkingSetMiB: 140,
  minimizedIdlePrivateWorkingSetMiB: 40,
  detachedMinimizedIdlePrivateWorkingSetMiB: 35, detachedMinimizedIdleCpuPercent: 0,
};

test("minimized readings with a debugger have a ceiling but are not compared with a baseline", () => {
  for (const [key, noisy, excessive] of [
    ["minimizedPrivateWorkingSetMiB", 400, 651],
    ["minimizedIdlePrivateWorkingSetMiB", 400, 651],
    ["minimizedIdleCpuPercent", 1, 4],
  ]) {
    checkReport({ ...desktop, [key]: noisy }, desktop);
    assert.throws(() => checkReport({ ...desktop, [key]: excessive }, desktop), new RegExp(key));
  }
});

test("disconnected measurements have separate limits and allow pre-disconnect baselines", () => {
  const older = { ...desktop };
  delete older.detachedMinimizedIdlePrivateWorkingSetMiB;
  delete older.detachedMinimizedIdleCpuPercent;
  checkReport(desktop, older);
  assert.throws(() => checkReport(older), /Invalid measurement for detachedMinimized/);
  assert.throws(() => checkReport({ ...desktop, detachedMinimizedIdleCpuPercent: 4 }, older),
    /detachedMinimizedIdleCpuPercent/);
  assert.throws(() => checkReport({ ...desktop, detachedMinimizedIdlePrivateWorkingSetMiB: 48 }, desktop),
    /detachedMinimizedIdlePrivateWorkingSetMiB/);
});

test("both minimized snapshots have independent ceilings, including with older baselines", () => {
  const older = { ...desktop };
  delete older.minimizedIdlePrivateWorkingSetMiB;
  checkReport(desktop, older);
  assert.throws(() => checkReport(older), /Invalid measurement for minimizedIdlePrivateWorkingSetMiB/);
  assert.throws(() => checkReport({ ...desktop, minimizedPrivateWorkingSetMiB: 651 }, older),
    /minimizedPrivateWorkingSetMiB/);
  assert.throws(() => checkReport({ ...desktop, minimizedIdlePrivateWorkingSetMiB: 651 }, older),
    /minimizedIdlePrivateWorkingSetMiB/);
  assert.throws(() => checkReport(desktop, { ...desktop, detachedMinimizedIdlePrivateWorkingSetMiB: null }),
    /Invalid baseline/);
});

test("absolute budgets apply even without a baseline", () => {
  checkReport(core);
  checkReport(desktop);
  assert.throws(() => checkReport({ ...core, attachmentRetainedMiB: 25 }), /attachmentRetainedMiB/);
  assert.throws(() => checkReport({ ...desktop, minimizedIdleCpuPercent: 4 }), /minimizedIdleCpuPercent/);
});

test("same-machine comparison allows jitter and rejects regressions", () => {
  checkReport({ ...desktop, medianClickToHeadingMs: 145, minimizedIdleCpuPercent: 0.15 }, desktop);
  assert.throws(() => checkReport({ ...desktop, medianClickToHeadingMs: 170 }, desktop), /medianClick/);
  assert.throws(() => checkReport({ ...core, attachmentPeakMiB: 60 }, core), /attachmentPeak/);
});

test("measurements and fixtures must match", () => {
  assert.throws(() => checkReport({ ...core, syncPeakMiB: 0 }), /Invalid measurement/);
  assert.throws(() => checkReport({ ...core, syncPeakMiB: NaN }), /Invalid measurement/);
  assert.throws(() => checkReport(core, { ...core, profile: "debug" }), /profile/);
  assert.throws(() => checkReport(core, { ...core, syncMessages: 20 }), /syncMessages/);
  assert.throws(() => checkReport(desktop, { ...desktop, messages: 25000 }), /messages/);
  assert.throws(() => checkReport(desktop, { ...desktop, inboxReloadMs: undefined }), /Invalid baseline/);
});
