import { mkdirSync, readFileSync, writeFileSync } from "node:fs";

// Broad ceilings catch large regressions. Same-machine comparisons can be stricter.
const limits = {
  desktop: {
    freshProfileSignInMs: 8000,
    inboxReloadMs: 5000,
    privateWorkingSetMiB: 650,
    minimizedPrivateWorkingSetMiB: 650,
    minimizedIdlePrivateWorkingSetMiB: 650,
    detachedMinimizedIdlePrivateWorkingSetMiB: 650,
    detachedMinimizedIdleCpuPercent: 3,
    idleCpuPercent: 3,
    minimizedIdleCpuPercent: 3,
    medianClickToHeadingMs: 500,
    medianSearchToRowMs: 800,
  },
  core: {
    syncPeakMiB: 96,
    attachmentPeakMiB: 128,
    attachmentRetainedMiB: 24,
  },
};

// Baselines from before each additional sampling phase lack these fields.
const laterMeasurements = new Set([
  "minimizedIdlePrivateWorkingSetMiB",
  "detachedMinimizedIdlePrivateWorkingSetMiB",
  "detachedMinimizedIdleCpuPercent",
]);

// The attached debugger keeps the minimized page partly awake, so these differ
// widely between runs of one build. The detached readings are compared instead.
const debuggerAttached = new Set([
  "minimizedPrivateWorkingSetMiB",
  "minimizedIdlePrivateWorkingSetMiB",
  "minimizedIdleCpuPercent",
]);

export function checkReport(report, baseline) {
  const budgets = limits[report.suite];
  if (!Object.hasOwn(limits, report.suite)) throw new Error("Unknown benchmark suite");
  if (baseline) {
    for (const key of ["suite", "profile", "messages", "syncMessages", "attachmentBytes", "theme"]) {
      if (baseline[key] !== report[key]) throw new Error("Different benchmark settings for " + key);
    }
  }
  const failures = [];
  for (const [key, ceiling] of Object.entries(budgets)) {
    const value = report[key];
    const minimum = key.endsWith("Percent") || key === "attachmentRetainedMiB" ? 0 : Number.EPSILON;
    if (!Number.isFinite(value) || value < minimum) throw new Error("Invalid measurement for " + key);
    let limit = ceiling;
    if (baseline && !debuggerAttached.has(key) && (!laterMeasurements.has(key) || Object.hasOwn(baseline, key))) {
      const previous = baseline[key];
      if (!Number.isFinite(previous) || previous < minimum) throw new Error("Invalid baseline for " + key);
      const allowance = key.endsWith("Percent") ? 0.25 : key.endsWith("MiB") ? 12 : 50;
      limit = Math.min(ceiling, previous + Math.max(previous * 0.3, allowance));
    }
    if (value > limit) failures.push(key + " measured " + value + " above " + limit.toFixed(2));
  }
  if (failures.length) throw new Error(failures.join("\n"));
}

export function saveReport(report) {
  const arg = process.argv.indexOf("--baseline");
  const baseline = arg < 0 ? undefined : JSON.parse(readFileSync(process.argv[arg + 1], "utf8"));
  const file = "test-results/" + report.suite + "-" + report.profile + ".json";
  mkdirSync("test-results", { recursive: true });
  const json = JSON.stringify(report, null, 2);
  console.log(json);
  writeFileSync(file, json + "\n");
  console.log("Saved " + file);
  checkReport(report, baseline);
}
