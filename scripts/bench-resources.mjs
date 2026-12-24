import { execFileSync } from "node:child_process";
import { saveReport } from "./bench-checks.mjs";

if (process.platform !== "win32") throw new Error("Working set measurements require Windows.");
const debug = process.argv.includes("--debug");

function measure(test) {
  const stdout = execFileSync("cargo", [
    "test", "--locked", ...(debug ? [] : ["--release"]),
    "--manifest-path", "src-tauri/Cargo.toml", "--lib", "commands::resources::" + test,
    "--", "--exact", "--ignored", "--nocapture",
  ], { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
  const result = stdout.match(/WINDHOVER_BENCH (\{.*\})/);
  if (!result) throw new Error("Missing resource measurements for " + test);
  return JSON.parse(result[1]);
}

const sync = measure("sync_memory");
const attachment = measure("attachment_memory");
const report = {
  suite: "core",
  profile: debug ? "debug" : "release",
  ...sync,
  ...attachment,
  attachmentRetainedMiB: Math.max(0, attachment.attachmentReleasedMiB - attachment.attachmentBeforeMiB),
};
for (const key of Object.keys(report)) {
  if (key.endsWith("MiB")) report[key] = Math.round(report[key] * 100) / 100;
}
saveReport(report);
