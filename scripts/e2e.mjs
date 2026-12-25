import assert from "node:assert/strict";
import { mkdirSync, readFileSync } from "node:fs";
import { chromium } from "playwright-core";

const executablePath =
  process.env.WINDHOVER_BROWSER ??
  "C:/Program Files/Google/Chrome/Application/chrome.exe";
const baseUrl = process.env.WINDHOVER_URL ?? "http://127.0.0.1:4173/";
const screenshotDir = "docs/screenshots";
mkdirSync(screenshotDir, { recursive: true });
const themeCatalog = JSON.parse(readFileSync("shared/themes.json", "utf8"));

const browser = await chromium.launch({
  executablePath,
  headless: true,
  args: ["--force-device-scale-factor=1", "--hide-scrollbars"],
});
const context = await browser.newContext({
  viewport: { width: 1440, height: 900 },
  deviceScaleFactor: 1,
  colorScheme: "light",
});
const page = await context.newPage();
const browserErrors = [];
page.on("pageerror", (error) => browserErrors.push(error.message));
page.on("console", (message) => {
  // The mail frame forbids scripts; Chrome says so when the test reaches into it.
  if (message.type() === "error" && !message.text().startsWith("Blocked script execution in 'about:srcdoc'")) {
    browserErrors.push(message.text());
  }
});

const shot = async (name) => {
  await page.waitForTimeout(260);
  await page.screenshot({ path: `${screenshotDir}/${name}.png` });
};

const resetDemo = async () => {
  await page.goto(baseUrl, { waitUntil: "networkidle" });
  await page.evaluate(() => {
    window.localStorage.removeItem("windhover.mock.v1");
    window.localStorage.removeItem("windhover.theme");
    window.localStorage.removeItem("windhover.colorTheme");
    window.localStorage.removeItem("windhover.themeCatalogVersion");
    window.localStorage.removeItem("windhover.lastSync.demo-personal");
  });
  await page.reload({ waitUntil: "networkidle" });
  await page.locator(".mail-row").first().waitFor();
  await page.locator(".message-header h1").waitFor();
};

const chooseFolder = async (label) => {
  await page.locator(`.nav-item[title="${label}"]`).click();
  await page.waitForFunction(
    (wanted) => document.querySelector(".list-title")?.textContent === wanted,
    label,
  );
  await page.waitForTimeout(260);
};

let step = 0;
const pass = (message) => {
  step += 1;
  console.log(`PASS ${String(step).padStart(2, "0")}  ${message}`);
};

const loadedChunk = (name) => page.evaluate((chunk) =>
  performance.getEntriesByType("resource").some((entry) =>
    new URL(entry.name).pathname.includes("/assets/" + chunk + "-"),
  ), name);

await resetDemo();
assert.equal(await loadedChunk("MailWorkspace"), true);
assert.equal(await loadedChunk("SignInScreen"), false);
assert.equal(await loadedChunk("ConnectMailbox"), false);

// 1. Initial state and visual capture.
assert.equal(await page.locator(".list-title").textContent(), "Inbox");
assert.match(await page.locator(".message-header h1").textContent(), /The quiet launch/);
assert.equal(await page.locator(".mail-row.is-selected").getAttribute("data-message-id"), "demo-001");
await page.waitForFunction(() => document.querySelector(".list-count")?.textContent?.startsWith("5 unread"));
assert.match(await page.locator(".list-count").textContent(), /5 unread · 18 messages/);
assert.equal(await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), 0);
assert.equal(await page.evaluate(() => document.fonts.check('16px "Newsreader Variable"')), true);
const backgrounds = await page.locator(".app").evaluate((app) =>
  ["::before", "::after"].map((pseudo) => getComputedStyle(app, pseudo).animationName),
);
assert.deepEqual(backgrounds, ["none", "none"], "idle glass backgrounds stay still");
await shot("01-inbox-light");
pass("inbox loads, selects the newest message, and marks it read");

// 2. Compose, attach a file, send, and find the sent copy.
await page.locator(".compose-button").click();
await page.locator(".compose-sheet").waitFor();
await page.locator("#compose-to").fill("mira@halcyonfield.example");
await page.locator("#compose-subject").fill("A calmer Monday");
await page.locator("#compose-body").fill(
  "Mira,\n\nA short note to confirm we are ready for Thursday.\n\nAvery",
);
await page.locator('input[type="file"]').setInputFiles({
  name: "launch-day.txt",
  mimeType: "text/plain",
  buffer: Buffer.from("One calm checklist, one steady launch.\n"),
});
await page.locator(".compose-attachment-chip").waitFor();
assert.match(await page.locator(".compose-attachment-chip").textContent(), /launch-day\.txt/);
await shot("02-compose");
await page.locator(".compose-send").click();
await page.locator(".compose-sheet").waitFor({ state: "detached" });
await page.getByText("Message sent.").waitFor();
await chooseFolder("Sent");
const firstSent = page.locator(".mail-row").first();
assert.match(await firstSent.textContent(), /mira/i);
assert.match(await firstSent.textContent(), /A calmer Monday/);
await page.waitForFunction(
  () => document.querySelector(".message-header h1")?.textContent === "A calmer Monday",
);
assert.match(await page.locator(".attachment-name").first().textContent(), /launch-day\.txt/);
await shot("03-sent");
await page.locator(".toast").waitFor({ state: "detached", timeout: 7000 });
pass("compose sends a message with an attachment and stores it in Sent");

// 3. Command palette message search and keyboard navigation.
await page.keyboard.press("Control+K");
await page.locator(".palette").waitFor();
await page.locator(".palette input").fill("11 minutes 40 seconds");
await page.waitForFunction(
  () =>
    Array.from(document.querySelectorAll(".palette-item")).some(
      (el) => el.getAttribute("data-message-id") === "demo-001",
    ),
);
await shot("04-command-palette");
const paletteIds = await page
  .locator(".palette-item[data-message-id]")
  .evaluateAll((els) => els.map((el) => el.getAttribute("data-message-id")));
const quietIndex = paletteIds.indexOf("demo-001");
assert.equal(quietIndex, 0);
await page.keyboard.press("Enter");
await page.locator(".palette").waitFor({ state: "detached" });
await page.waitForFunction(
  () => document.querySelector(".message-header h1")?.textContent === "The quiet launch: final cut for Thursday",
);
assert.equal(await page.locator(".nav-item.is-active").getAttribute("title"), "Starred");
pass("command palette searches the local index and opens a message from Starred");

// 4. Dark theme capture and toggle back.
await page.getByRole("button", { name: "Switch to dark theme" }).click();
await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
await page.waitForTimeout(350);
assert.match(await page.locator(".message-header h1").textContent(), /The quiet launch/);
await shot("05-starred-dark");
await page.getByRole("button", { name: "Switch to light theme" }).click();
await page.waitForFunction(() => document.documentElement.dataset.theme === "light");
pass("appearance switches between light and dark themes");

// 5. Settings: appearance, shortcuts, and account form.
await page.getByRole("button", { name: "Open settings" }).click();
await page.locator(".settings-sheet").waitFor();
await page.getByRole("tab", { name: "Appearance" }).click();
await page.locator('.mode-card[data-mode="dark"]').click();
await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
await shot("06-settings-appearance-dark");
await page.locator('.mode-card[data-mode="light"]').click();
await page.waitForFunction(() => document.documentElement.dataset.theme === "light");
await page.locator('.color-theme-card[data-theme-id="mist"]').click();
await page.waitForFunction(() => document.documentElement.dataset.themeId === "mist");
assert.equal(
  await page.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--accent").trim(),
  ),
  themeCatalog.themes.find((theme) => theme.id === "mist").palette.light.accent,
);
await page.locator('.color-theme-card[data-theme-id="liquid-glass"]').click();
await page.waitForFunction(
  () => document.documentElement.dataset.themeId === "liquid-glass",
);
await page.getByRole("tab", { name: "Shortcuts" }).click();
assert.match(await page.locator(".settings-body").textContent(), /Open command palette/);
await shot("07-settings-shortcuts");
await page.getByRole("tab", { name: "Accounts" }).click();
await page.getByRole("button", { name: "Add an account" }).click();
await page.locator('.provider-option[data-provider="imap"]').click();
await page.getByRole("button", { name: "Fastmail", exact: true }).click();
assert.equal(await page.getByLabel("IMAP server").inputValue(), "imap.fastmail.com");
assert.equal(await page.getByLabel("SMTP server").inputValue(), "smtp.fastmail.com");
assert.equal(await page.getByLabel("IMAP port").inputValue(), "993");
assert.equal(await page.getByLabel("SMTP port").inputValue(), "587");
await page.getByLabel("Account name").fill("Work");
await page.getByLabel("Your name").fill("Avery Lane");
await page.getByLabel("Email address").fill("avery@example.com");
await page.getByLabel("App password").fill("app-password-example");
await shot("08-add-account");
await page.getByRole("button", { name: "Close settings" }).click();
await page.locator(".settings-sheet").waitFor({ state: "detached" });
pass("settings switches mode and color theme, lists shortcuts, and prefills IMAP presets");
// The account's own folders are listed and can be opened.
await chooseFolder("Projects");
await chooseFolder("Inbox");

// 6. Direct search, clear, and a second visual pass in the Inbox.
await chooseFolder("Inbox");
await page.keyboard.press("/");
assert.equal(await page.locator("#mail-search").evaluate((el) => el === document.activeElement), true);
await page.keyboard.type("invoice");
await page.waitForFunction(() => document.querySelector(".list-title")?.textContent === "Search results");
await page.waitForFunction(() =>
  Array.from(document.querySelectorAll(".mail-subject")).some((el) => el.textContent?.includes("Invoice #K-2048")),
);
await shot("09-search");
await page.keyboard.press("Escape");
await page.waitForFunction(() => document.querySelector(".list-title")?.textContent === "Inbox");
await page.waitForTimeout(320);
assert.equal(await page.locator("#mail-search").inputValue(), "");
pass("search finds messages through FTS5 and Escape restores the folder");

// 7. Star, archive, and navigate between archive and inbox.
await page.locator('.mail-row[data-message-id="demo-002"] .star-btn').click();
await page.waitForFunction(() => {
  const button = document.querySelector('.mail-row[data-message-id="demo-002"] .star-btn');
  return button?.getAttribute("aria-pressed") === "true";
});
await chooseFolder("Starred");
await page.waitForFunction(
  () => document.querySelector(".list-count")?.textContent === "6 starred messages",
);
await chooseFolder("Inbox");

await page.locator('.mail-row[data-message-id="demo-002"]').waitFor();
await page.locator('.mail-row[data-message-id="demo-002"] .mail-open').click();
await page.waitForFunction(
  () => document.querySelector(".message-header h1")?.textContent === "One small thing before we lock the brief",
);
await page.getByRole("button", { name: "Archive message" }).click();
await page.getByText("Message archived.").waitFor();
await page.waitForFunction(() => !document.querySelector('.mail-row[data-message-id="demo-002"]'));
await chooseFolder("Archive");
assert.match(await page.locator(".mail-row").first().textContent(), /One small thing before we lock the brief/);
await page.getByRole("button", { name: "Move to Trash" }).click();
await page.getByText("Message moved to Trash.").waitFor();
await page.waitForFunction(() => !document.querySelector('.mail-row[data-message-id="demo-002"]'));
await chooseFolder("Trash");
assert.match(await page.locator(".mail-row").first().textContent(), /One small thing before we lock the brief/);
await chooseFolder("Inbox");
await page.waitForTimeout(300);
pass("star, archive, trash, counts, and folder navigation update the local index");

// 8. Return to the pristine demo for the final canonical screenshots.
await resetDemo();
await page.locator(".mail-row").first().waitFor();
await page.waitForTimeout(650);
await shot("01-inbox-light");
await page.waitForFunction(() => document.fonts.status === "loaded");

// Embedded and remote images have independent controls, scoped to this message.
let trackerRequests = 0;
await page.route("https://tracker.test/**", (route) => {
  trackerRequests += 1;
  return route.abort();
});
await page.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  state.messages.find((message) => message.id === "demo-001").bodyHtml =
    '<img src="cid:logo@demo.test">'.repeat(2) + '<img src="https://tracker.test/pixel">';
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await page.reload({ waitUntil: "networkidle" });
const loadEmbedded = page.getByRole("button", { name: "Load embedded images" });
await loadEmbedded.waitFor();
assert.equal(await page.locator(".email-content img[src]").count(), 0);
const readerFrame = await page.locator("main.reader").elementHandle();
const firstBody = await page.locator(".reader-scroll").elementHandle();
await loadEmbedded.click();
await page.waitForFunction(() => document.querySelectorAll('.email-content img[src^="data:image/gif"]').length === 2);
await page.getByText("One remote image is blocked").waitFor();
await page.locator('.mail-row[data-message-id="demo-002"] .mail-open').click();
await page.getByRole("heading", { name: "One small thing before we lock the brief" }).waitFor();
await page.locator('.mail-row[data-message-id="demo-001"] .mail-open').click();
await loadEmbedded.waitFor();
assert.equal(await page.locator(".email-content img[src]").count(), 0);
assert.equal(await readerFrame.evaluate((el) => el === document.querySelector("main.reader")), true);
assert.equal(await firstBody.evaluate((el) => el.isConnected), false);
await readerFrame.dispose();
await firstBody.dispose();
assert.equal(trackerRequests, 0);
await page.unroute("https://tracker.test/**");
pass("embedded images load on demand, stay local and reset on navigation");

// Sender-designed mail keeps its own styles in a frame that cannot run scripts.
await page.evaluate(() => {
  const nest = (inner) => `<table width="100%" cellpadding="0"><tr><td>${inner}</td></tr></table>`;
  const state = JSON.parse(window.localStorage.getItem("windhover.mock.v1"));
  state.messages.find((message) => message.id === "demo-001").bodyHtml =
    "<style>html, body { height: 100% !important } #deep { color: rgb(1, 2, 3) }</style><div style='width:900px;height:400px'>Banner</div><script>parent.hacked = 1</script>" +
    '<img alt="Signature" src="CID:logo%40demo.test"><img alt="Missing" src="cid:missing">' +
    '<img src="https://tracker.invalid/p.gif" onerror="parent.hacked = 1">' +
    nest(nest(nest(nest(nest('<span id="deep">Build succeeded</span>'))))) +
    nest('<table width="100%"><tr><td bgcolor="#007acc"><a href="https://example.com/">View results</a></td></tr></table>') +
    "<table><tr><td>Order</td><td>PT-1</td></tr><tr><td>Total</td><td>$5</td></tr></table>";
  window.localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await page.reload({ waitUntil: "networkidle" });
const mailFrame = page.frameLocator(".mail-frame");
await mailFrame.locator("#deep").waitFor();
assert.equal(await page.locator(".mail-frame").getAttribute("sandbox"), "allow-same-origin");
const mail = await mailFrame.locator("body").evaluate((body) => {
  const deep = body.querySelector("#deep");
  return {
    size: parseFloat(getComputedStyle(deep).fontSize),
    color: getComputedStyle(deep).color,
    active: body.querySelectorAll("script, [onerror], img[src]").length,
    background: body.querySelector("[bgcolor]")?.getAttribute("bgcolor"),
  };
});
assert.deepEqual(mail, { size: 14, color: "rgb(1, 2, 3)", active: 0, background: "#007acc" });
await page.getByText("One remote image is blocked").waitFor();
await page.getByRole("button", { name: "Load embedded images" }).click();
await page.waitForFunction(() => {
  const doc = document.querySelector(".mail-frame")?.contentDocument;
  return doc?.querySelector('img[alt="Signature"]')?.naturalWidth === 1;
});
assert.equal(await mailFrame.locator("img[src]").count(), 1);
assert.equal(await mailFrame.locator('img[alt="Missing"]').getAttribute("src"), null);
await page.getByText("One remote image is blocked").waitFor();
await page.getByText(/Some embedded images are missing/).waitFor();
// The frame grows to its content, and shortcuts still work from inside it.
await page.waitForFunction(() => {
  const frame = document.querySelector(".mail-frame");
  const content = frame.contentDocument.getElementById("windhover-mail");
  return frame.clientHeight >= content.getBoundingClientRect().height;
});
const frameHeight = () => page.locator(".mail-frame").evaluate((frame) => frame.clientHeight);
const settled = await frameHeight();
await page.waitForTimeout(500);
assert.equal(await frameHeight(), settled, "the frame must not keep growing");
await shot("19-designed-mail");
const frameFilter = () => page.locator(".mail-frame").evaluate((el) => getComputedStyle(el).filter);
assert.equal(await frameFilter(), "none");
await page.getByRole("button", { name: "Switch to dark theme" }).click();
await page.waitForFunction(() => document.querySelector(".mail-frame")?.classList.contains("is-dark"));
await page.waitForTimeout(800);
assert.match(await frameFilter(), /invert/);
assert.equal(
  await page.frameLocator(".mail-frame").locator("html").evaluate((el) => el.classList.contains("windhover-dark")),
  true,
);
await shot("20-designed-mail-dark");
await page.getByRole("button", { name: "Switch to light theme" }).click();
await page.waitForFunction(() => !document.querySelector(".mail-frame")?.classList.contains("is-dark"));
await mailFrame.locator("#deep").click();
await page.keyboard.press("Control+K");
await page.locator(".palette").waitFor();
await page.keyboard.press("Escape");
await page.locator(".palette").waitFor({ state: "detached" });
await mailFrame.getByRole("link", { name: "View results" }).click();
assert.equal(await mailFrame.locator("#deep").count(), 1, "a link must not navigate the frame");
assert.equal(await page.evaluate(() => window.hacked), undefined);
await resetDemo();
pass("designed mail keeps its styles in a script-free frame, with remote images blocked");

// 9. Theme catalog: complete light/dark token application, screenshots, persistence, and palette cycle.
const openAppearance = async () => {
  await page.getByRole("button", { name: "Open settings" }).click();
  await page.locator(".settings-sheet").waitFor();
  await page.getByRole("tab", { name: "Appearance" }).click();
  await page.waitForTimeout(180);
};

const closeSettingsSheet = async () => {
  await page.getByRole("button", { name: "Close settings" }).click();
  await page.locator(".settings-sheet").waitFor({ state: "detached" });
};

const chooseMode = async (mode) => {
  await page.locator(`.mode-card[data-mode="${mode}"]`).click();
  await page.waitForFunction(
    (wanted) => document.documentElement.dataset.theme === wanted,
    mode,
  );
};

const chooseColorTheme = async (id) => {
  await page.locator(`.color-theme-card[data-theme-id="${id}"]`).click();
  await page.waitForFunction(
    (wanted) => document.documentElement.dataset.themeId === wanted,
    id,
  );
};

// An older install with a saved editorial theme should migrate to the new
// Liquid Glass default exactly once, instead of showing a stale palette.
await page.evaluate(() => {
  window.localStorage.setItem("windhover.colorTheme", "windhover");
  window.localStorage.removeItem("windhover.themeCatalogVersion");
});
await page.reload({ waitUntil: "networkidle" });
await page.locator(".mail-row").first().waitFor();
await page.waitForFunction(() => document.documentElement.dataset.themeId === "liquid-glass");

await openAppearance();
await page.setViewportSize({ width: 1440, height: 1080 });
await page.waitForTimeout(320);
await shot("13-theme-picker");
await page.setViewportSize({ width: 1440, height: 900 });

for (const theme of themeCatalog.themes) {
  for (const mode of ["light", "dark"]) {
    await chooseMode(mode);
    await chooseColorTheme(theme.id);
    const actual = await page.evaluate(() => {
      const styles = getComputedStyle(document.documentElement);
      return {
        accent: styles.getPropertyValue("--accent").trim(),
        sidebar: styles.getPropertyValue("--sidebar").trim(),
        reader: styles.getPropertyValue("--reader").trim(),
        listBg: styles.getPropertyValue("--list-bg").trim(),
        themeId: document.documentElement.dataset.themeId,
        mode: document.documentElement.dataset.theme,
      };
    });
    const expected = theme.palette[mode];
    assert.deepEqual(actual, {
      accent: expected.accent,
      sidebar: expected.sidebar,
      reader: expected.reader,
      listBg: expected["list-bg"],
      themeId: theme.id,
      mode,
    });
  }
}

await chooseMode("light");
await chooseColorTheme("liquid-glass");
await closeSettingsSheet();
await shot("14-liquid-glass-light");

await openAppearance();
await chooseMode("dark");
await chooseColorTheme("liquid-glass");
await closeSettingsSheet();
await shot("15-liquid-glass-dark");

await openAppearance();
await chooseMode("dark");
await chooseColorTheme("espresso");
await closeSettingsSheet();
await shot("16-espresso-dark");

await openAppearance();
await chooseMode("light");
await chooseColorTheme("mist");
await closeSettingsSheet();
await shot("17-mist-light");

await page.reload({ waitUntil: "networkidle" });
await page.locator(".mail-row").first().waitFor();
await page.waitForFunction(() => document.documentElement.dataset.themeId === "mist");
assert.equal(await page.evaluate(() => document.documentElement.dataset.theme), "light");
assert.equal(
  await page.evaluate(() =>
    getComputedStyle(document.documentElement).getPropertyValue("--accent").trim(),
  ),
  themeCatalog.themes.find((theme) => theme.id === "mist").palette.light.accent,
);
pass(
  "old saved palettes migrate to Liquid Glass, and all 5 themes apply their light/dark tokens and persist",
);

await page.keyboard.press("Control+K");
await page.locator(".palette").waitFor();
await page.locator(".palette input").fill("cycle color theme");
await page.waitForFunction(() =>
  Array.from(document.querySelectorAll(".palette-item")).some((el) =>
    el.textContent?.includes("Currently Mist"),
  ),
);
await page.keyboard.press("Enter");
await page.locator(".palette").waitFor({ state: "detached" });
await page.waitForFunction(
  () => document.documentElement.dataset.themeId === "liquid-glass",
);
pass("command palette cycles the color theme");

// 10. Liquid tab indicators stretch and settle on filter and Settings tab changes.
const waitForIndicator = async (container, activeSelector) => {
  await page.waitForFunction(
    ({ container, activeSelector }) => {
      const group = document.querySelector(container);
      const indicator = group?.querySelector(".liquid-tab-indicator");
      const active = group?.querySelector(activeSelector);
      if (!indicator || !active) return false;
      const ir = indicator.getBoundingClientRect();
      const ar = active.getBoundingClientRect();
      return (
        indicator.getAnimations().every((animation) => animation.playState === "finished") &&
        Math.abs(ir.x - ar.x) < 0.75 &&
        Math.abs(ir.width - ar.width) < 0.75 &&
        Math.abs(ir.y - ar.y) < 0.75
      );
    },
    { container, activeSelector },
  );
};

const sampleStretchAt = async (container, activeSelector, at = 220) => {
  await page.waitForFunction(
    (container) => {
      const indicator = document
        .querySelector(container)
        ?.querySelector(".liquid-tab-indicator");
      return (
        indicator?.getAnimations().some((animation) => animation.playState === "running") ??
        false
      );
    },
    container,
  );
  return page.evaluate(
    ({ container, activeSelector, at }) => {
      const group = document.querySelector(container);
      const indicator = group?.querySelector(".liquid-tab-indicator");
      const active = group?.querySelector(activeSelector);
      if (!indicator || !active) return null;
      const animation = indicator.getAnimations().find(
        (entry) => entry.playState === "running",
      );
      if (!animation) return null;
      animation.pause();
      animation.currentTime = at;
      const ir = indicator.getBoundingClientRect();
      const ar = active.getBoundingClientRect();
      animation.play();
      return { indicatorWidth: ir.width, activeWidth: ar.width };
    },
    { container, activeSelector, at },
  );
};

// Liquid Glass uses Glisse's segmented control for the filter.
const radio = (name) => page.getByRole("radio", { name, exact: true });
assert.equal(await radio("All").getAttribute("aria-checked"), "true");
await radio("Unread").click();
assert.equal(await radio("Unread").getAttribute("aria-checked"), "true");
await page.waitForFunction(
  () => document.querySelectorAll(".mail-row:not(.skeleton-row)").length > 0 &&
    [...document.querySelectorAll(".mail-row")].every((row) => row.classList.contains("is-unread") || row.classList.contains("is-selected")),
);
await page.keyboard.press("ArrowRight");
assert.equal(await radio("Starred").getAttribute("aria-checked"), "true");
await radio("All").click();

// The other themes keep Windhover's own sliding indicator.
await openAppearance();
await chooseColorTheme("mist");
await closeSettingsSheet();
assert.equal(
  await page.locator('.segmented button[aria-pressed="true"]').getAttribute("data-filter"),
  "all",
);
await page.locator('.segmented button[data-filter="starred"]').click();
const filterStretch = await sampleStretchAt(".segmented", '[aria-pressed="true"]');
assert.ok(filterStretch, "the filter indicator should have a running animation");
assert.ok(
  filterStretch.indicatorWidth > filterStretch.activeWidth + 1,
  "the filter indicator should stretch toward the next tab",
);
await waitForIndicator(".segmented", '[aria-pressed="true"]');
await page.locator('.segmented button[data-filter="all"]').click();
await waitForIndicator(".segmented", '[aria-pressed="true"]');

await openAppearance();
await chooseColorTheme("liquid-glass");
await closeSettingsSheet();
await page.getByRole("button", { name: "Open settings" }).click();
await page.locator(".settings-sheet").waitFor();
await page.getByRole("tab", { name: "Appearance" }).click();
const settingsStretch = await sampleStretchAt(
  ".settings-tabs",
  '[role="tab"][aria-selected="true"]',
);
assert.ok(settingsStretch, "the Settings tab indicator should animate");
assert.ok(
  settingsStretch.indicatorWidth > settingsStretch.activeWidth + 1,
  "the Settings tab indicator should stretch toward the new tab",
);
await waitForIndicator(".settings-tabs", '[role="tab"][aria-selected="true"]');

// A rapid second tap must retarget the in-flight indicator without a jump.
await page.getByRole("tab", { name: "Shortcuts" }).click();
await page.waitForTimeout(70);
await page.getByRole("tab", { name: "Accounts" }).click();
await waitForIndicator(".settings-tabs", '[role="tab"][aria-selected="true"]');
await closeSettingsSheet();
await openAppearance();
await chooseColorTheme("mist");
await closeSettingsSheet();

await page.emulateMedia({ reducedMotion: "reduce" });
await page.locator('.segmented button[data-filter="unread"]').click();
await page.waitForTimeout(60);
const reducedIndicator = await page.evaluate(() => {
  const indicator = document.querySelector(".segmented .liquid-tab-indicator");
  const active = document.querySelector('.segmented button[aria-pressed="true"]');
  if (!indicator || !active) return null;
  const ir = indicator.getBoundingClientRect();
  const ar = active.getBoundingClientRect();
  return {
    animations: indicator.getAnimations().length,
    delta: Math.abs((ir.x + ir.width / 2) - (ar.x + ar.width / 2)),
  };
});
assert.ok(reducedIndicator);
assert.equal(reducedIndicator.animations, 0);
assert.ok(reducedIndicator.delta < 0.75);
await page.emulateMedia({ reducedMotion: "no-preference" });
await page.locator('.segmented button[data-filter="all"]').click();
await waitForIndicator(".segmented", '[aria-pressed="true"]');
await openAppearance();
await chooseColorTheme("liquid-glass");
await closeSettingsSheet();
pass(
  "liquid tab indicators stretch, retarget mid-flight and settle; reduced motion snaps cleanly",
);

// 11. A narrow-screen check: list opens first, then a message, then back.
const mobileContext = await browser.newContext({
  viewport: { width: 430, height: 900 },
  deviceScaleFactor: 1,
  colorScheme: "light",
});
const mobile = await mobileContext.newPage();
mobile.on("pageerror", (error) => browserErrors.push(`mobile: ${error.message}`));
await mobile.goto(baseUrl, { waitUntil: "networkidle" });
await mobile.evaluate(() => window.localStorage.removeItem("windhover.mock.v1"));
await mobile.reload({ waitUntil: "networkidle" });
await mobile.locator(".mail-row").first().waitFor();
assert.equal(await mobile.locator(".reader").isVisible(), false);
assert.equal(await mobile.evaluate(() => document.documentElement.scrollWidth - window.innerWidth), 0);
await mobile.screenshot({ path: `${screenshotDir}/10-mobile-list.png` });
await mobile.locator(".mail-row.is-selected .mail-open").click();
await mobile.locator(".reader").waitFor({ state: "visible" });
await mobile.waitForTimeout(350);
await mobile.screenshot({ path: `${screenshotDir}/11-mobile-reader.png` });
await mobile.getByRole("button", { name: "Move to folder", exact: true }).click();
await mobile.getByRole("option", { name: "Projects" }).waitFor();
assert.equal(await mobile.locator(".move-dialog").evaluate((el) => el.scrollWidth <= el.clientWidth), true);
await mobile.getByRole("button", { name: "Cancel move" }).click();
await mobile.getByRole("button", { name: "Back to message list" }).click();
await mobile.locator(".list-pane").waitFor({ state: "visible" });
await mobileContext.close();
pass("narrow layout shows list, opens a message, and returns without horizontal overflow");

// 12. With no account the app asks to sign in; each provider leads to a mailbox.
const empty = () =>
  page.evaluate(() => {
    window.localStorage.setItem(
      "windhover.mock.v1",
      JSON.stringify({ version: 3, accounts: [], messages: [] }),
    );
  });
await empty();
await page.reload({ waitUntil: "networkidle" });
await page.getByRole("heading", { name: "Sign in to Windhover" }).waitFor();
assert.equal(await page.locator(".sidebar").count(), 0);
assert.equal(await loadedChunk("SignInScreen"), true);
assert.equal(await loadedChunk("MailWorkspace"), false);
assert.equal(await loadedChunk("GlassLayer"), false);
assert.equal(await page.evaluate(() => window.windhoverTest.syncs.length), 0);
await page.keyboard.press("c");
assert.equal(await page.locator(".compose-sheet").count(), 0);
await shot("18-sign-in");

await page.locator('.provider-option[data-provider="gmail"]').click();
assert.equal(await page.getByLabel("IMAP server").count(), 0);
await page.getByLabel("Your name").fill("Avery Lane");
await page.getByLabel("Email address").fill("avery@example.com");
await page.getByLabel("App password", { exact: true }).fill("wrong");
await page.getByRole("button", { name: "Test & add account" }).click();
await page.getByRole("alert").getByText("sign-in was rejected").waitFor();
await page.getByLabel("App password", { exact: true }).fill("abcd efgh ijkl mnop");
await shot("08-add-account");
await page.getByRole("button", { name: "Test & add account" }).click();
await page.locator(".sidebar").waitFor();
await page.getByText("Gmail connected.", { exact: false }).waitFor();

// Removing the last account returns to the sign-in screen.
page.once("dialog", (dialog) => void dialog.accept());
await page.getByRole("button", { name: "Open settings" }).click();
await page.getByRole("button", { name: "Remove Gmail" }).click();
await page.getByRole("heading", { name: "Sign in to Windhover" }).waitFor();

await page.locator('.provider-option[data-provider="microsoft"]').click();
await page.getByRole("button", { name: "Sign in with Microsoft", exact: true }).click();
await page.getByRole("alert").getByText("client) ID first").waitFor();

// Some organizations only let an administrator approve an app.
assert.equal(await page.locator(".admin-approval").count(), 0);
await page.getByLabel("Application (client) ID").fill("99999999-2222-3333-4444-555555555555");
await page.getByRole("button", { name: "Sign in with Microsoft", exact: true }).click();
await page.getByRole("alert").getByText("has to approve Windhover").waitFor();
await page.evaluate(() => {
  window.copied = [];
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: {
      writeText: async (text) => {
        if (window.copyFails) throw new Error("blocked");
        window.copied.push(text);
      },
    },
  });
});
await page.getByText("Need admin approval").focus();
await page.keyboard.press("Enter");
await page.getByRole("button", { name: "Copy message" }).click();
await page.getByText("Message copied.").waitFor();
await page.getByRole("button", { name: "Copy only the link" }).click();
await page.getByText("Link copied.").waitFor();
const [approvalMessage, approvalLink] = await page.evaluate(() => window.copied);
assert.equal(
  new URL(approvalLink).searchParams.get("client_id"),
  "99999999-2222-3333-4444-555555555555",
);
assert.ok(approvalMessage.includes(approvalLink));
await page.evaluate(() => (window.copyFails = true));
await page.getByRole("button", { name: "Copy message" }).click();
assert.equal(await page.getByLabel("Copying did not work").inputValue(), approvalMessage);
pass("a blocked organization is explained, with a message to copy for its administrator");

await page.getByLabel("Application (client) ID").fill("11111111-2222-3333-4444-555555555555");
await page.getByRole("button", { name: "Sign in with Microsoft", exact: true }).click();
await page.locator(".sidebar").waitFor();
await page.getByText("Outlook connected.", { exact: false }).waitFor();
pass("sign-in screen connects Gmail and Microsoft accounts and returns when none are left");

assert.deepEqual(browserErrors, [], `browser errors: ${browserErrors.join("\n")}`);
await browser.close();
console.log(`\n${step} checks passed. Screenshots are in ${screenshotDir}/`);
