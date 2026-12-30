import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";

// Launches the built desktop executable with a local WebView2 debugging port,
// then drives the real Tauri page over CDP. This exercises the Rust IPC path,
// the bundled frontend, and the native window close button.

const exe =
  process.env.WINDHOVER_EXE ??
  path.resolve("src-tauri/target/release/windhover.exe");
if (!existsSync(exe)) {
  console.error(`Built executable not found: ${exe}\nRun npm run desktop:build first.`);
  process.exit(1);
}

const port = Number(process.env.WINDHOVER_CDP_PORT ?? 9223);
const sleep = (milliseconds) =>
  new Promise((resolve) => setTimeout(resolve, milliseconds));
const benchmark = process.argv.includes("--bench");
if (!benchmark) mkdirSync("docs/screenshots", { recursive: true });

// The agent shell may not be allowed to create AppData folders for a newly
// built executable. Windhover supports WINDHOVER_DATA_DIR for a portable/test data
// root, so the smoke test can isolate its state inside the workspace.
const smokeDataDir = benchmark
  ? mkdtempSync(path.resolve("src-tauri/target/bench-"))
  : path.resolve(".windhover-smoke");
function removeSmokeData() {
  if (!existsSync(smokeDataDir)) return;
  try {
    rmSync(smokeDataDir, {
      recursive: true,
      force: true,
      maxRetries: 16,
      retryDelay: 350,
    });
  } catch (error) {
    // WebView2 can keep a metrics file mapped for a moment after its window
    // closes. This folder only belongs to the smoke test, so a leftover is
    // harmless and is retried at the start of the next run.
    console.warn(`Smoke data cleanup deferred: ${error.code ?? error.message}`);
  }
}
if (!benchmark) removeSmokeData();

// The entry Windows uses for notifications belongs to the installed app.
const notificationEntry = () =>
  spawnSync("reg", ["query", "HKCU\\Software\\Classes\\AppUserModelId\\desktop.windhover.mail"], {
    encoding: "utf8",
  }).stdout;
const entryBefore = notificationEntry();

let logs = "";
const launched = performance.now();
const child = spawn(exe, [], {
  env: {
    ...process.env,
    WINDHOVER_DATA_DIR: smokeDataDir,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  },
  stdio: ["ignore", "pipe", "pipe"],
});
child.stdout.on("data", (chunk) => {
  logs += String(chunk);
});
child.stderr.on("data", (chunk) => {
  logs += String(chunk);
});
let exited = false;
let exitInfo = null;
child.on("exit", (code, signal) => {
  exited = true;
  exitInfo = { code, signal };
});

async function waitForDebugger() {
  const deadline = performance.now() + 40_000;
  while (performance.now() < deadline) {
    if (exited) {
      throw new Error(`Windhover exited before its window appeared: ${JSON.stringify(exitInfo)}\n${logs}`);
    }
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (response.ok) return;
    } catch {
      // The WebView process is still starting.
    }
    await sleep(benchmark ? 50 : 500);
  }
  throw new Error(`Timed out waiting for WebView2 debugger on port ${port}.\n${logs}`);
}

function killChildIfNeeded() {
  if (!exited) {
    try {
      child.kill();
    } catch {
      // The process may already be gone.
    }
  }
}

let browser;
try {
  await waitForDebugger();
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
  const contexts = browser.contexts();
  const existingPages = contexts.flatMap((context) => context.pages());
  // The CDP endpoint can be ready a beat before the WebView finishes navigating,
  // so an existing page may still be at its initial empty URL here.
  let page =
    existingPages.find((candidate) =>
      /tauri|localhost|127\.0\.0\.1/.test(candidate.url()),
    ) ?? existingPages[0];
  if (!page) {
    page = await contexts[0].waitForEvent("page", { timeout: 15_000 });
  }

  await page.waitForFunction(
    () => window.location.href.includes("tauri.localhost"),
    undefined,
    { timeout: 30_000 },
  );
  // A fresh data folder has no accounts, so the app asks to sign in.
  await page.getByRole("heading", { name: "Sign in to Windhover" }).waitFor({ timeout: 30_000 });
  const freshProfileSignInMs = Math.round(performance.now() - launched);
  const shell = await page.evaluate(async () => ({
    title: document.title,
    hasTauriRuntime: "__TAURI_INTERNALS__" in window,
    accounts: await window.__TAURI_INTERNALS__.invoke("list_accounts"),
    microsoft: await window.__TAURI_INTERNALS__.invoke("microsoft_config"),
  }));
  console.log("Desktop WebView2 page:", JSON.stringify(shell));
  assert.equal(shell.hasTauriRuntime, true, "The real Tauri runtime must be present.");
  assert.equal(shell.title, "Windhover Mail");
  assert.deepEqual(shell.accounts, []);
  if (!benchmark) await page.screenshot({ path: "docs/screenshots/12-desktop-webview2.png" });
  console.log("PASS  a new install holds no accounts and shows the sign-in screen.");

  if (entryBefore) {
    assert.equal(notificationEntry(), entryBefore);
    console.log("PASS  the installed app's notification entry is left alone.");
  }

  // Designed mail is shown in a frame that inherits the app's content policy.
  const frame = await page.evaluate(async () => {
    const iframe = document.createElement("iframe");
    iframe.setAttribute("sandbox", "allow-same-origin");
    iframe.srcdoc = '<style>p { color: rgb(1, 2, 3) }</style><p style="font-size: 31px">mail</p>';
    const loaded = new Promise((resolve) => iframe.addEventListener("load", resolve, { once: true }));
    document.body.append(iframe);
    await loaded;
    const paragraph = iframe.contentDocument.querySelector("p");
    let clicked = false;
    iframe.contentDocument.addEventListener("click", () => (clicked = true));
    paragraph.click();
    const { color, fontSize } = iframe.contentWindow.getComputedStyle(paragraph);
    iframe.remove();
    return { color, fontSize, clicked };
  });
  assert.deepEqual(frame, { color: "rgb(1, 2, 3)", fontSize: "31px", clicked: true });
  console.log("PASS  the mail frame keeps the sender's styles and reports clicks.");

  // Every mail command must accept what the page sends. With no account or
  // message each one should get as far as its own answer, not a format error.
  const answers = await page.evaluate(async () => {
    const content = {
      to: "", cc: "", bcc: "", subject: "Hi", body: "", mode: "new",
      replyToId: null, replyToName: "", attachmentsFrom: null,
    };
    const calls = {
      save_draft: { request: { id: null, accountId: "none", content, attachments: null } },
      load_draft: { id: "none" },
      close_drafts: { accountId: "none" },
      discard_draft: { accountId: "none", id: "none" },
      load_attachments: { id: "none" },
      save_attachment: { id: "none", index: 0 },
      open_attachment: { id: "none", index: 0 },
      sync_account: { accountId: "none", inboxOnly: true, inboxReady: "__CHANNEL__:1" },
      notify_new_mail: { accountId: "none", messages: [] },
    };
    const results = {};
    for (const [name, args] of Object.entries(calls)) {
      results[name] = await window.__TAURI_INTERNALS__.invoke(name, args).then(
        () => "ok",
        (error) => {
          if (name === "sync_account" && error?.needsSignIn !== false) {
            throw new Error("Missing accounts must not report a rejected sign-in.");
          }
          return typeof error === "string" ? error : (error.message ?? JSON.stringify(error));
        },
      );
    }
    return results;
  });
  for (const [name, answer] of Object.entries(answers)) {
    assert.match(answer, /^ok$|no longer|not been synced/, `${name}: ${answer}`);
  }
  console.log("PASS  draft, attachment, sync and notification commands answer the page.");

  // A failed connection must reach the real backend and save nothing.
  await page.locator('.provider-option[data-provider="imap"]').click();
  await page.getByLabel("Account name").fill("Smoke");
  await page.getByLabel("Your name").fill("Smoke Test");
  await page.getByLabel("Email address").fill("smoke@example.test");
  await page.getByLabel("App password", { exact: true }).fill("not-a-password");
  await page.getByLabel("IMAP server").fill("imap.example.test");
  await page.getByLabel("SMTP server").fill("smtp.example.test");
  await page.getByRole("button", { name: "Test & add account" }).click();
  await page.getByRole("alert").getByText("Could not connect").waitFor({ timeout: 30_000 });
  assert.deepEqual(
    await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("list_accounts")),
    [],
  );
  console.log("PASS  an unreachable server is reported and nothing is saved.");

  // The app registration is built in, so there is no ID to type. The button is
  // not pressed: it would open a browser.
  assert.equal(shell.microsoft.hasBuiltInClientId, true);
  await page.locator('.provider-option[data-provider="microsoft"]').click();
  await page.getByRole("button", { name: "Sign in with Microsoft", exact: true }).waitFor();
  assert.match(shell.microsoft.approvalUrl, /\/organizations\/v2\.0\/adminconsent\?client_id=[0-9a-f-]{36}&/);
  // Copying the approval message needs this. Nothing is copied here, to leave
  // the clipboard of whoever runs the test alone.
  const clipboard = await page.evaluate(async () => ({
    available: typeof navigator.clipboard?.writeText === "function",
    permission: (await navigator.permissions.query({ name: "clipboard-write" })).state,
  }));
  assert.deepEqual(clipboard, { available: true, permission: "granted" });
  assert.equal(await page.getByLabel("Application (client) ID").count(), 0);
  console.log("PASS  Microsoft sign-in is ready without entering a client ID.");

  if (benchmark) {
    const { benchDesktop } = await import("./bench-desktop.mjs");
    await benchDesktop(page, child.pid, smokeDataDir, freshProfileSignInMs, async (measure) => {
      const url = page.url();
      await browser.close();
      const result = await measure();
      browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
      page = browser.contexts().flatMap((context) => context.pages()).find((p) => p.url() === url);
      if (!page) throw new Error("Could not reconnect to the mailbox after restore.");
      return { page, result };
    });
  }

  // Closing through the real titlebar control should shut the host process down.
  await page.getByRole("button", { name: "Close window" }).click();
  for (let attempt = 0; attempt < 40 && !exited; attempt += 1) {
    await sleep(250);
  }
  if (!exited) {
    throw new Error("The window closed but the Windhover process did not exit.");
  }
  console.log("PASS  native titlebar close exited Windhover.", JSON.stringify(exitInfo));
  try {
    await browser.close();
  } catch {
    // The CDP transport closes with the window.
  }
} finally {
  killChildIfNeeded();
  // This folder is created only for this smoke run.
  await sleep(800);
  removeSmokeData();
}
