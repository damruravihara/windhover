import assert from "node:assert/strict";
import { chromium } from "playwright-core";

// Drafts, attachments, forwarding, replies and background checks, against the
// in-browser mail engine. Screens and themes are covered by e2e.mjs.

const executablePath =
  process.env.WINDHOVER_BROWSER ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const baseUrl = process.env.WINDHOVER_URL ?? "http://127.0.0.1:4173/";
const browser = await chromium.launch({ executablePath, headless: true });
const browserErrors = [];

const openApp = async () => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  page.on("pageerror", (error) => browserErrors.push(error.message));
  return page;
};
const ready = (page) => page.locator(".message-header h1").waitFor();
const chooseFolder = async (page, label) => {
  await page.locator(`.nav-item[title="${label}"]`).click();
  await page.waitForFunction(
    (wanted) => document.querySelector(".list-title")?.textContent === wanted,
    label,
  );
  await page.waitForTimeout(250);
};
const openRow = async (page, id) => {
  await page.locator(`.mail-row[data-message-id="${id}"] .mail-open`).click();
  await page.waitForTimeout(250);
};
const hooks = (page, read) => page.evaluate(read);
const drafts = (page) =>
  page.evaluate(() =>
    JSON.parse(localStorage.getItem("windhover.mock.v1")).messages.filter(
      (message) => message.folder === "drafts" && message.id.startsWith("draft-"),
    ),
  );
let step = 0;
const pass = (message) => {
  step += 1;
  console.log(`PASS ${String(step).padStart(2, "0")}  ${message}`);
};

// Removed form fields should be collectible even while this message stays open.
const retention = await openApp();
await retention.goto(baseUrl);
await ready(retention);
await retention.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const message = state.messages.find((entry) => entry.id === "demo-001");
  message.bodyHtml = "<p>Visible text</p>" + '<input value="discarded-field">'.repeat(5000);
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await retention.reload();
await retention.locator(".email-content").getByText("Visible text").waitFor();
assert.equal(await retention.locator(".email-content input").count(), 0);
const cdp = await retention.context().newCDPSession(retention);
await cdp.send("HeapProfiler.collectGarbage");
const { result: prototype } = await cdp.send("Runtime.evaluate", { expression: "HTMLInputElement.prototype" });
const { objects } = await cdp.send("Runtime.queryObjects", { prototypeObjectId: prototype.objectId });
const { result: retained } = await cdp.send("Runtime.callFunctionOn", {
  objectId: objects.objectId,
  functionDeclaration: 'function () { return this.filter(input => input.value === "discarded-field").length; }',
});
assert.equal(retained.value, 0);
await retention.context().close();
pass("the reader releases discarded form fields while keeping the message visible");

// Cleaning reuses the sanitizer's document. Its images must never load early,
// and its shape must survive what the second parse used to repair.
const cleaning = await openApp();
const trackerRequests = [];
await cleaning.route("https://tracker.test/**", (route) => {
  trackerRequests.push(route.request().url());
  return route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg"/>' });
});
await cleaning.addInitScript(() => {
  window.messageParses = 0;
  const parse = DOMParser.prototype.parseFromString;
  DOMParser.prototype.parseFromString = function (input, type) {
    if (String(input).includes("parse-marker")) window.messageParses += 1;
    return parse.call(this, input, type);
  };
});
await cleaning.goto(baseUrl);
await ready(cleaning);
await cleaning.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const bodies = {
    "demo-002":
      '<body is="x-page"><p is="x-line" class="app" id="root">parse-marker</p>' +
      '<img src="https://tracker.test/plain" srcset="https://tracker.test/set 2x" onerror="window.hacked = true">' +
      '<svg><style><img src="https://tracker.test/svg" onerror="window.hacked = true"></style></svg>' +
      '<noscript><p title="</noscript><img src=https://tracker.test/noscript>"></noscript>' +
      '<a href="javascript:window.hacked = true">bad link</a></body>',
    "demo-003": '<html><head><style>p { color: red }</style></head><frameset><frame src="https://tracker.test/frame"></frameset></html>',
    "demo-004": "<style>p { color: red }</style><p>Long message</p>" + "<br>".repeat(200_000),
  };
  for (const message of state.messages) message.bodyHtml = bodies[message.id] ?? message.bodyHtml;
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await cleaning.reload();
await ready(cleaning);
await cleaning.evaluate(() => { window.messageParses = 0; });
await openRow(cleaning, "demo-002");
const cleaned = cleaning.locator(".email-content");
await cleaned.getByText("parse-marker").waitFor();
assert.equal(await cleaning.evaluate(() => window.messageParses), 1);
assert.equal(await cleaned.locator("[class], [id], [onerror], [srcset], img[src], svg, a[href]").count(), 0);
assert.equal(await cleaning.evaluate(() => window.hacked), undefined);
assert.deepEqual(trackerRequests, []);
await cleaning.getByRole("button", { name: "Show images" }).click();
await cleaned.locator('img[src="https://tracker.test/plain"]').scrollIntoViewIfNeeded();
for (let wait = 0; wait < 50 && trackerRequests.length < 2; wait += 1) await cleaning.waitForTimeout(100);
await cleaning.waitForTimeout(250);
// The parser moves the picture out of the SVG, so it is an ordinary image here.
assert.deepEqual(trackerRequests.toSorted(), ["https://tracker.test/plain", "https://tracker.test/svg"]);
trackerRequests.length = 0;
await openRow(cleaning, "demo-003");
await cleaning.frameLocator(".mail-frame").locator("#windhover-mail").waitFor({ state: "attached" });
await openRow(cleaning, "demo-004");
await cleaning.frameLocator(".mail-frame").getByText("Long message").waitFor();
assert.deepEqual(trackerRequests, []);
await cleaning.context().close();
pass("mail is parsed once, stays offline until allowed, and odd or very long pages still open");

// If the reader cannot load, leave unread mail untouched until retry succeeds.
const startup = await openApp();
await startup.route("**/assets/MailWorkspace-*.js", (route) => route.abort());
await startup.goto(baseUrl, { waitUntil: "networkidle" });
await startup.getByRole("alert").filter({ hasText: "could not load this screen" }).waitFor();
const firstUnread = () => startup.evaluate(() =>
  !JSON.parse(localStorage.getItem("windhover.mock.v1")).messages.find((message) => message.id === "demo-001").isRead,
);
assert.equal(await firstUnread(), true);
await startup.unroute("**/assets/MailWorkspace-*.js");
await startup.getByRole("button", { name: "Try again" }).click();
await ready(startup);
await startup.waitForFunction(() =>
  JSON.parse(localStorage.getItem("windhover.mock.v1")).messages.find((message) => message.id === "demo-001").isRead,
);
await startup.context().close();
pass("failed workspace loads preserve unread mail and allow retry");

// A slow initial read must not trap the user or override a later selection.
const slow = await openApp();
await slow.route("**/assets/MailWorkspace-*.js", async (route) => {
  await slow.evaluate(() => {
    window.windhoverTest.holdMessage = new Promise((resolve) => { window.releaseMessage = resolve; });
  });
  await route.continue();
});
await slow.goto(baseUrl);
await slow.getByLabel("Opening message").waitFor();
await slow.evaluate(() => { delete window.windhoverTest.holdMessage; });
await slow.locator('[data-message-id="demo-002"] .mail-open').click();
const nextHeading = slow.getByRole("heading", { name: "One small thing before we lock the brief" });
await nextHeading.waitFor();
await slow.evaluate(() => window.releaseMessage());
await slow.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
assert.equal(await nextHeading.isVisible(), true);
assert.equal(await slow.locator('[data-message-id="demo-001"].is-unread').count(), 1);
pass("a slow first message leaves the inbox usable and stays unread when skipped");

await slow.unroute("**/assets/MailWorkspace-*.js");
await slow.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const first = state.messages.find((message) => message.id === "demo-001");
  state.messages = [{ ...first, folder: "folder:Projects", isRead: false }];
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await slow.reload();
await slow.getByRole("heading", { name: "A quiet inbox" }).waitFor();
await slow.locator('.nav-item[title="Projects"] .nav-count').filter({ hasText: "1" }).waitFor();
assert.equal(await slow.locator(".message-header").count(), 0);
pass("an empty inbox still loads custom folders and unread counts");

// A state update merges the small list row into the reader. It must leave
// the full addresses intact for subsequent replies.
await slow.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const message = state.messages[0];
  message.folder = "sent";
  message.fromEmail = state.accounts[0].email;
  message.to = [
    { name: "Rae", email: "rae@example.test" },
    { name: "Lee", email: "lee@example.test" },
  ];
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await slow.reload();
await chooseFolder(slow, "Sent");
await ready(slow);
await slow.locator(".mail-sender").filter({ hasText: "Rae" }).waitFor();
await slow.locator(".mail-row .star-btn").click();
await slow.getByRole("button", { name: "Reply all", exact: true }).click();
const replyToAll = await slow.locator("#compose-to").inputValue();
assert.match(replyToAll, /rae@example\.test/);
assert.match(replyToAll, /lee@example\.test/);
await slow.context().close();
pass("sent rows show the first recipient and Reply All keeps every address after starring");

// A reading pause should produce one low-memory hint. Activity wakes the
// reader immediately and a later burst postpones the next hint.
const idle = await openApp();
await idle.clock.install();
await idle.goto(baseUrl, { waitUntil: "networkidle" });
await ready(idle);
const changes = () => idle.evaluate(() => window.windhoverTest.idleChanges);
await idle.clock.fastForward(20_000);
await idle.keyboard.press("Shift");
await idle.clock.fastForward(15_000);
assert.deepEqual(await changes(), []);
await idle.clock.fastForward(16_000);
assert.deepEqual(await changes(), [true]);
await idle.clock.fastForward(60_000);
assert.deepEqual(await changes(), [true]);
await idle.locator('[data-message-id="demo-002"] .mail-open').click();
await idle.getByRole("heading", { name: "One small thing before we lock the brief" }).waitFor();
await idle.keyboard.press("Shift");
assert.deepEqual(await changes(), [true, false]);
await idle.clock.fastForward(31_000);
await idle.evaluate(() => window.dispatchEvent(new WheelEvent("wheel")));
assert.deepEqual(await changes(), [true, false, true, false]);
await idle.context().close();
pass("idle mail requests low memory once and resumes on input without repeated hints");

const threads = await openApp();
await threads.goto(baseUrl, { waitUntil: "networkidle" });
await ready(threads);
await threads.evaluate(() => {
  const fixture = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const sample = fixture.messages[0];
  const entry = (id, subject, age, links) => ({
    ...sample, id, subject, timestamp: Date.now() - age * 60000, isRead: id === "latest",
    folder: "inbox", snippet: "postcard", threadIds: links.map((link) => `<${link}@mail.test>`),
  });
  fixture.messages = [
    entry("latest", "Final details", 1, ["middle", "latest"]),
    entry("unrelated", "Final details", 2, ["separate"]),
    entry("middle", "Re: Travel plans", 3, ["first", "middle"]),
    entry("first", "Travel plans", 2000, ["first"]),
  ];
  localStorage.setItem("windhover.mock.v1", JSON.stringify(fixture));
});
await threads.reload({ waitUntil: "networkidle" });
await ready(threads);
const rows = threads.locator(".mail-row");
const toggle = threads.locator(".conversation-toggle");
const mode = threads.getByRole("button", { name: "Group by conversation" });
const selectedRow = () => threads.locator(".mail-row.is-selected").getAttribute("data-message-id");
assert.equal(await rows.count(), 2, "matching subjects alone do not join a thread");
assert.match(await toggle.getAttribute("aria-label"), /3 messages, 2 unread/);
await threads.keyboard.press("j");
assert.equal(await selectedRow(), "unrelated", "navigation skips collapsed replies");
await threads.keyboard.press("k");
await toggle.click();
assert.deepEqual(await rows.evaluateAll((items) => items.map((item) => item.dataset.messageId)),
  ["latest", "middle", "first", "unrelated"]);
assert.equal(await rows.locator(".unread-dot").count(), 2, "expanding does not mark replies read");
await threads.keyboard.press("j");
await threads.getByRole("heading", { name: "Re: Travel plans", exact: true }).waitFor();
await toggle.click();
assert.equal(await selectedRow(), "middle");
assert.match(await toggle.getAttribute("aria-label"), /3 messages, 1 unread/);
await toggle.click();
const middleStar = threads.locator('[data-message-id="middle"] .star-btn');
const latestStar = threads.locator('[data-message-id="latest"] .star-btn');
const initialStar = await middleStar.getAttribute("aria-pressed");
const otherStar = await latestStar.getAttribute("aria-pressed");
await middleStar.click();
assert.notEqual(await middleStar.getAttribute("aria-pressed"), initialStar);
assert.equal(await latestStar.getAttribute("aria-pressed"), otherStar);
await middleStar.click();
assert.equal(await middleStar.getAttribute("aria-pressed"), initialStar);
assert.equal(await rows.count(), 4, "updating a reply preserves the expanded group");
await threads.locator("#mail-search").fill("postcard");
await threads.getByRole("heading", { name: "Search results" }).waitFor();
assert.equal(await rows.count(), 4, "search keeps every match visible");
assert.equal(await toggle.count(), 0);
await threads.keyboard.press("Escape");
await mode.click();
await threads.reload({ waitUntil: "networkidle" });
await ready(threads);
assert.equal(await mode.getAttribute("aria-pressed"), "false");
assert.equal(await rows.count(), 4);
await threads.context().close();
pass("linked replies expand without reading, navigation follows visible rows and list preference persists");

const filing = await openApp();
await filing.goto(baseUrl, { waitUntil: "networkidle" });
await ready(filing);
const moveButton = filing.getByRole("button", { name: "Move to folder", exact: true });
const picker = filing.getByRole("dialog", { name: "Move to folder" });
const findFolder = picker.getByRole("combobox");
const originalSubject = await filing.locator(".message-header h1").textContent();
await moveButton.click();
await findFolder.waitFor();
assert.equal(await picker.getByRole("option", { name: /Inbox|Drafts|Starred/ }).count(), 0);
await filing.keyboard.press("ArrowDown");
assert.equal(await picker.getByRole("option", { selected: true }).textContent(), "Archive");
await findFolder.fill("unavailable");
await filing.keyboard.press("Enter");
await picker.getByText("No matching folders").waitFor();
await filing.keyboard.press("Escape");
await picker.waitFor({ state: "detached" });
assert.equal(await filing.locator(".message-header h1").textContent(), originalSubject);
await filing.context().setOffline(true);
await filing.locator(".status-title").getByText("Offline").waitFor();
await filing.keyboard.press("m");
await findFolder.waitFor();
await filing.keyboard.type("proJ");
await filing.keyboard.press("Enter");
await filing.getByText("Message moved to Projects. Will sync on reconnect.").waitFor();
assert.equal(await filing.locator('.mail-row[data-message-id="demo-001"]').count(), 0);
await filing.context().setOffline(false);
await filing.reload({ waitUntil: "networkidle" });
await ready(filing);
await chooseFolder(filing, "Projects");
await ready(filing);
assert.equal(await filing.locator(".message-header h1").textContent(), originalSubject);
await moveButton.click();
await findFolder.waitFor();
assert.equal(await picker.getByRole("option", { name: "Projects" }).count(), 0);
await picker.getByRole("option", { name: "Inbox" }).click();
await filing.getByText("Message moved to Inbox.").waitFor();
await chooseFolder(filing, "Inbox");
await ready(filing);
assert.equal(await filing.locator(".message-header h1").textContent(), originalSubject);
await filing.context().close();
pass("folder picker filters destinations, cancels safely and preserves offline moves after reload");

const page = await openApp();
await page.goto(baseUrl, { waitUntil: "networkidle" });
await ready(page);

// On a busy computer the next frame can be late. The cursor must not jump to
// another field after someone has started typing, and the shortcut that opens
// the message must not be typed into it.
await page.evaluate(() => {
  window.realFrames = [window.requestAnimationFrame, window.cancelAnimationFrame];
  window.requestAnimationFrame = (callback) =>
    window.setTimeout(() => callback(performance.now()), 400);
  window.cancelAnimationFrame = (id) => window.clearTimeout(id);
});
for (const round of ["first", "second"]) {
  await page.keyboard.press("c");
  await page.locator("#compose-subject").focus();
  await page.keyboard.type("Busy");
  await page.waitForTimeout(600);
  await page.keyboard.type(" day");
  assert.equal(await page.locator("#compose-subject").inputValue(), "Busy day", `${round} message`);
  assert.equal(await page.locator("#compose-to").inputValue(), "", `${round} message`);
  page.once("dialog", (dialog) => void dialog.accept());
  await page.getByRole("button", { name: "Discard" }).click();
  await page.locator(".compose-sheet").waitFor({ state: "detached" });
}
await page.evaluate(() => {
  [window.requestAnimationFrame, window.cancelAnimationFrame] = window.realFrames;
});
await page.keyboard.press("c");
await page.waitForFunction(() => document.activeElement?.id === "compose-to");
await page.keyboard.press("Escape");
await page.locator(".compose-sheet").waitFor({ state: "detached" });
pass("the cursor starts in To and stays where someone types, even on a slow computer");

// 1. Escape keeps the draft; it can be reopened, changed and sent.
const body = page.locator("#compose-body");
await page.keyboard.press("c");
await page.locator(".compose-sheet").waitFor();
await page.keyboard.press("Escape");
await page.locator(".compose-sheet").waitFor({ state: "detached" });
assert.equal((await drafts(page)).length, 0, "an empty message leaves no draft");

await page.keyboard.press("c");
await page.locator("#compose-to").fill("mira@halcyonfield.example, half-typ");
await page.locator("#compose-subject").fill("Unfinished");
await body.fill("First thought");
await page.locator('input[type="file"]').setInputFiles({
  name: "plan.txt",
  mimeType: "text/plain",
  buffer: Buffer.from("plan"),
});
await page.locator(".compose-attachment-chip").waitFor();
await body.focus();
await page.keyboard.press("Escape");
await page.getByText("Saved to Drafts.").waitFor();
assert.equal(await page.locator(".compose-sheet").count(), 0);

await page.reload({ waitUntil: "networkidle" });
await ready(page);
await chooseFolder(page, "Drafts");
const [saved] = await drafts(page);
await openRow(page, saved.id);
await page.getByRole("button", { name: "Edit draft" }).click();
await page.locator(".compose-sheet").waitFor();
assert.equal(await page.locator("#compose-to").inputValue(), "mira@halcyonfield.example, half-typ");
assert.equal(await body.inputValue(), "First thought");
assert.equal(await page.locator(".compose-attachment-chip").count(), 1);
await body.fill("Second thought");
// Autosave, without closing.
await page.waitForFunction(() =>
  localStorage.getItem("windhover.mock.v1").includes("Second thought"),
);
let stored = await drafts(page);
assert.equal(stored.length, 1, "editing must not add a second draft");
assert.equal(stored[0].draft.attachments.length, 1, "typing must not drop the files");
await page.locator("#compose-to").fill("mira@halcyonfield.example");
await page.keyboard.press("Control+Enter");
await page.getByText("Message sent.").waitFor();
assert.equal((await drafts(page)).length, 0, "a sent draft is gone");
let sent = await hooks(page, () => window.windhoverTest.sent.at(-1));
assert.equal(sent.body, "Second thought");
assert.equal(sent.attachments.length, 1);
pass("drafts survive Escape and a restart, save while typing, and go once sent");

// 2. A failed save keeps the composer open; starting another message saves this one.
await chooseFolder(page, "Inbox");
await page.keyboard.press("c");
await page.locator("#compose-subject").fill("Precious");
await hooks(page, () => (window.windhoverTest.failDrafts = true));
await page.keyboard.press("Escape");
await page.getByRole("alert").getByText("The disk is full").waitFor();
assert.equal(await page.locator("#compose-subject").inputValue(), "Precious");
await hooks(page, () => (window.windhoverTest.failDrafts = false));
await page.locator(".compose-button").click();
await page.waitForFunction(() => document.querySelector("#compose-subject")?.value === "");
stored = await drafts(page);
assert.deepEqual(stored.map((draft) => draft.subject), ["Precious"]);
await page.locator("#compose-subject").fill("Mistake");
page.once("dialog", (dialog) => void dialog.accept());
await page.getByRole("button", { name: "Discard draft" }).click();
await page.locator(".compose-sheet").waitFor({ state: "detached" });
await page.waitForTimeout(1000);
assert.equal((await drafts(page)).length, 1, "a discarded draft must not be saved afterwards");
pass("a failed save keeps the text, a new message saves the old one, and Discard discards");

// 3. Replies quote the original with its lines and keep the caret on top.
await openRow(page, "demo-002");
await page.keyboard.press("r");
await body.waitFor();
await page.waitForTimeout(200);
await page.keyboard.type("Agreed.");
const reply = await body.inputValue();
assert.match(reply, /^Agreed\.\n\nOn .+ wrote:\n> /);
assert.ok(reply.split("\n").filter((line) => line.startsWith("> ")).length > 1, reply);
await page.keyboard.press("Control+Enter");
await page.getByText("Message sent.").first().waitFor();
sent = await hooks(page, () => window.windhoverTest.sent.at(-1));
assert.equal(sent.replyToId, "demo-002");
await page.keyboard.press("r");
await body.waitFor();
await page.keyboard.press("Escape");
await page.locator(".compose-sheet").waitFor({ state: "detached" });
assert.equal((await drafts(page)).length, 1, "an untouched reply is not worth a draft");
pass("replies quote the message, start at the top and name the message they answer");

// Quoting must not look back over the whole text at every element. The limit is
// far above a normal run and far below what that took for this message.
const long = await openApp();
await long.goto(baseUrl);
await ready(long);
await long.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  const message = state.messages.find((entry) => entry.id === "demo-001");
  message.bodyText = "Taken from HTML";
  message.bodyHtml = "<p>First<br>Second</p><ul><li>One</li><li>Two</li></ul>" +
    "<table><tr><td>Left</td><td>Right</td></tr></table>" +
    "<div><p>Synthetic planning <b>notes</b></p></div>".repeat(16_000) + "<p>The end</p>";
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await long.reload();
await ready(long);
await long.frameLocator(".mail-frame").getByText("The end").waitFor();
const quoteStart = Date.now();
await long.getByRole("button", { name: "Reply", exact: true }).click();
await long.locator("#compose-body").waitFor();
const quoteMs = Date.now() - quoteStart;
const longReply = await long.locator("#compose-body").inputValue();
assert.match(longReply, /wrote:\n> First\n> Second\n>\n> One\n> Two\n> Left Right\n> Synthetic planning notes\n>\n> Synthetic/);
assert.match(longReply, /\n> The end$/);
assert.equal(longReply.split("> Synthetic planning notes").length - 1, 16_000);
assert.ok(quoteMs < 8_000, `Quoting a long message took ${quoteMs} ms.`);
await long.context().close();
pass("a very long message is quoted promptly with its lines");

// 4. Received files with deferred sizes open and save, and can be forwarded.
await page.evaluate(() => {
  const state = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  state.messages.find((message) => message.id === "demo-001").attachments[0].size = 0;
  localStorage.setItem("windhover.mock.v1", JSON.stringify(state));
});
await page.reload({ waitUntil: "networkidle" });
await ready(page);
await openRow(page, "demo-001");
await page.getByText("Size unavailable", { exact: true }).waitFor();
await page.getByRole("button", { name: "Open launch-cut-v12.pdf" }).click();
await page.waitForFunction(() => window.windhoverTest.opened.length === 1);
assert.equal(await hooks(page, () => window.windhoverTest.opened[0]), "demo-001/0");
await page.getByRole("button", { name: "Save shot-list.csv" }).click();
await page.getByText("Saved to Downloads as shot-list (1).csv.").waitFor();
await page.screenshot({ path: "docs/screenshots/20-attachments.png" });

await hooks(page, () => {
  window.windhoverTest.failFiles = true;
  window.windhoverTest.holdFiles = new Promise((resolve) => { window.releaseFiles = resolve; });
});
await page.getByRole("button", { name: "Forward" }).click();
await page.getByText("Adding the original files...").waitFor();
const send = page.locator(".compose-send");
assert.equal(await send.isDisabled(), true, "nothing may be sent without its files");
await hooks(page, () => window.releaseFiles());
await page.getByRole("alert").getByText("did not answer in time").waitFor();
assert.equal(await send.isDisabled(), true);
await hooks(page, () => (window.windhoverTest.failFiles = false));
await page.getByRole("button", { name: "Try again" }).click();
await page.locator(".compose-attachment-chip").nth(1).waitFor();
assert.equal(await send.isDisabled(), false);
await page.screenshot({ path: "docs/screenshots/21-forward.png" });
await page.locator("#compose-to").fill("jonah@halcyonfield.example");
await page.keyboard.press("Control+Enter");
await page.getByText("Message forwarded.").waitFor();
sent = await hooks(page, () => window.windhoverTest.sent.at(-1));
assert.deepEqual(sent.attachments.map((file) => file.name), ["launch-cut-v12.pdf", "shot-list.csv"]);
assert.equal(sent.attachments[0].size, 5, "forwarding uses the downloaded size");
assert.equal(sent.replyToId, null, "a forward starts its own conversation");
await page.getByRole("button", { name: "Forward" }).click();
await page.locator(".compose-attachment-chip").nth(1).waitFor();
await body.focus();
await page.keyboard.press("Escape");
await page.locator(".compose-sheet").waitFor({ state: "detached" });
assert.equal((await drafts(page)).length, 1, "an untouched forward is not worth a draft");
pass("attachments open and save, and forwards wait for and carry the original files");
await page.context().close();

// 5. New mail arrives without being asked for and without being marked read.
const quiet = await openApp();
await quiet.clock.install();
await quiet.addInitScript(() => {
  document.hasFocus = () => false;
});
await quiet.goto(baseUrl, { waitUntil: "networkidle" });
await ready(quiet);
const syncs = () => hooks(quiet, () => window.windhoverTest.syncs);
assert.deepEqual((await syncs()).map((sync) => sync.inboxOnly), [false]);
const selected = await quiet.locator(".mail-row.is-selected").getAttribute("data-message-id");
await hooks(quiet, () =>
  window.windhoverTest.incoming.push({ subject: "Arrived alone", fromName: "Priya Raman" }),
);
await quiet.clock.runFor(2 * 60_000 + 15_000);
const arrived = quiet.locator(".mail-row", { hasText: "Arrived alone" });
await arrived.waitFor();
assert.equal((await syncs()).at(-1).inboxOnly, true);
assert.equal(
  await quiet.locator(".mail-row.is-selected").getAttribute("data-message-id"),
  selected,
  "the open message stays open",
);
assert.match(await arrived.getAttribute("class"), /is-unread/);
const [notice] = await hooks(quiet, () => window.windhoverTest.notified);
assert.equal(notice.messages[0].subject, "Arrived alone");

await quiet.clock.runFor(15 * 60_000);
const kinds = (await syncs()).map((sync) => sync.inboxOnly);
assert.equal(kinds.filter((inboxOnly) => !inboxOnly).length, 2, "one full sync in 15 minutes");
assert.ok(kinds.length >= 7 && kinds.length <= 10, `${kinds.length} checks`);
assert.equal(await hooks(quiet, () => window.windhoverTest.notified.length), 1);

// Clicking the notification opens that message, wherever the app was.
await quiet.locator('.nav-item[title="Sent"]').click();
await quiet.evaluate(
  ({ accountId, messages }) => window.windhoverTest.openMessage(accountId, messages[0].id),
  notice,
);
await quiet.waitForFunction(
  () => document.querySelector(".message-header h1")?.textContent === "Arrived alone",
);
await quiet.context().close();
pass("the Inbox is checked every two minutes, announces new mail and opens it from there");

// A hidden window's timers run about once a minute and can land just short of it.
const hidden = await openApp();
await hidden.clock.install();
await hidden.addInitScript(() => {
  document.hasFocus = () => false;
  const real = window.setInterval;
  window.setInterval = (run, ms, ...rest) => real(run, ms === 10_000 ? 59_900 : ms, ...rest);
});
await hidden.goto(baseUrl, { waitUntil: "networkidle" });
await ready(hidden);
const checks = () => hooks(hidden, () => window.windhoverTest.syncs.length);
// Start from a check made by the timer, which is when the interval is exact.
const opening = await checks();
for (let tick = 0; tick < 4 && (await checks()) === opening; tick++) {
  await hidden.clock.runFor(59_900);
}
const counts = [await checks()];
assert.equal(counts[0], opening + 1, "the timer made a check");
for (let tick = 0; tick < 6; tick++) {
  await hidden.clock.runFor(59_900);
  counts.push(await checks());
}
assert.deepEqual(
  counts.map((count) => count - counts[0]),
  [0, 0, 1, 1, 2, 2, 3],
  "a hidden window checks the Inbox on every second tick",
);
// Retry delays run from the end of the failed check, so the matching tick is always early.
await hidden.evaluate(() => {
  window.windhoverTest.syncProblems["demo-personal"] = "connection";
});
let failed = await checks();
for (let tick = 0; tick < 3 && (await checks()) === failed; tick++) {
  await hidden.clock.runFor(59_900);
}
assert.equal(await checks(), ++failed, "the first check fails");
const retries = [];
for (let tick = 1; tick <= 13; tick++) {
  await hidden.clock.runFor(59_900);
  if ((await checks()) > failed) {
    retries.push(tick);
    failed = await checks();
  }
}
assert.deepEqual(retries, [1, 2, 4, 8, 13], "retries start on the tick nearest their delay");
await hidden.context().close();
pass("slowed timers in a hidden window do not delay Inbox checks or retries");

// A new mailbox shows its Inbox while the other folders are still downloading.
const fresh = await openApp();
await fresh.goto(baseUrl, { waitUntil: "networkidle" });
await ready(fresh);
await fresh.evaluate(() => {
  const fixture = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  fixture.accounts = [{ ...fixture.accounts[0], id: "fresh", label: "Fresh" }];
  localStorage.setItem("windhover.mock.v1", JSON.stringify(fixture));
});
await fresh.addInitScript(() => {
  let test;
  Object.defineProperty(window, "windhoverTest", {
    get: () => test,
    set: (hooks) => {
      test = hooks;
      if (window.name === "broken") {
        hooks.syncProblems.fresh = "interrupted";
      }
      hooks.incoming.push(
        { subject: "First letter", fromName: "Mira" },
        { subject: "Second letter", fromName: "Noor" },
      );
      hooks.holdSync = new Promise((done) => (window.releaseInbox = done));
      hooks.holdFolders = new Promise((done) => (window.releaseFolders = done));
    },
  });
});
await fresh.reload({ waitUntil: "networkidle" });
await fresh.getByLabel("Loading messages").waitFor();
assert.equal(await fresh.getByText("A quiet inbox").count(), 0, "nothing claims to be empty yet");
await fresh.evaluate(() => window.releaseInbox());
await fresh.locator(".mail-row", { hasText: "First letter" }).waitFor();
await fresh.locator(".status-title").filter({ hasText: "Syncing mail..." }).waitFor();
const freshSynced = () =>
  fresh.evaluate(() => localStorage.getItem("windhover.lastSync.fresh"));
assert.equal(await freshSynced(), null, "the sync is not finished");
assert.equal(await fresh.locator(".toast").count(), 0);
await chooseFolder(fresh, "Sent");
await fresh.getByLabel("Loading messages").waitFor();
await chooseFolder(fresh, "Inbox");
await fresh.locator(".mail-open", { hasText: "First letter" }).click();
await fresh.locator(".message-header h1", { hasText: "First letter" }).waitFor();
await fresh.evaluate(() => window.releaseFolders());
await fresh.getByText("Synced · 2 new.").waitFor();
assert.equal(await fresh.locator(".toast").count(), 1);
assert.ok(await freshSynced());
assert.match(await fresh.locator(".message-header h1").textContent(), /First letter/);
assert.equal(await hooks(fresh, () => window.windhoverTest.syncs.length), 1);

// Losing the connection after the Inbox keeps what was shown.
await fresh.evaluate(() => localStorage.removeItem("windhover.lastSync.fresh"));
await fresh.evaluate(() => (window.name = "broken"));
await fresh.reload({ waitUntil: "networkidle" });
await fresh.evaluate(() => window.releaseInbox());
await fresh.waitForFunction(() => document.querySelectorAll(".mail-row").length === 4);
await fresh.evaluate(() => window.releaseFolders());
await fresh.locator(".status-title").filter({ hasText: "Sync interrupted" }).waitFor();
assert.equal(await fresh.locator(".mail-row").count(), 4);
await fresh.context().close();
pass("a new mailbox shows its Inbox before the other folders finish");

const recovery = await openApp();
await recovery.clock.install();
await recovery.goto(baseUrl, { waitUntil: "networkidle" });
await ready(recovery);
const status = recovery.locator(".status-title");
const button = recovery.getByRole("button", { name: "Sync mail now" });
const waitStatus = (text) => status.filter({ hasText: text }).waitFor();
const attempts = () => recovery.evaluate(() => window.windhoverTest.syncs);
const lastSuccess = () => recovery.evaluate(() => localStorage.getItem("windhover.lastSync.demo-personal"));
const problem = (kind) => recovery.evaluate((value) => {
  window.windhoverTest.syncProblems["demo-personal"] = value;
}, kind);
const initial = await lastSuccess();
assert.ok(initial);
await recovery.context().setOffline(true);
await waitStatus("Offline");
assert.equal(await button.isDisabled(), true);
await recovery.clock.fastForward(5000);
assert.equal((await attempts()).length, 1);
await recovery.evaluate(() =>
  window.windhoverTest.incoming.push({ subject: "Before interruption", fromName: "Mira" }),
);
await problem("interrupted");
await recovery.context().setOffline(false);
await waitStatus("Sync interrupted");
await problem("connection");
assert.equal((await attempts()).length, 2, "reconnect does not wait for the focus cooldown");
await recovery.clock.fastForward(20000);
assert.equal((await attempts()).length, 2);
await recovery.clock.fastForward(20000);
assert.equal((await attempts()).length, 3);
await recovery.clock.fastForward(40000);
assert.equal((await attempts()).length, 3, "the second retry waits longer");
await problem("pending");
await recovery.clock.fastForward(30000);
await waitStatus("Changes pending");
const partial = recovery.locator(".mail-row", { hasText: "Before interruption" });
await partial.waitFor();
assert.match(await partial.getAttribute("class"), /is-unread/);
assert.equal((await attempts()).length, 4);
assert.ok((await attempts()).every((call) => !call.inboxOnly), "failed full sync retries all folders");
assert.equal(await lastSuccess(), initial, "a partial upload cannot advance the last success");
await problem("signin");
await button.click();
await waitStatus("Check sign-in");
await recovery.clock.fastForward(20 * 60000);
assert.equal((await attempts()).length, 5, "rejected credentials pause automatic checks");
await problem(null);
await button.click();
await waitStatus("Synced just now");
assert.notEqual(await lastSuccess(), initial);
pass("offline recovery, increasing retries, pending uploads and rejected sign-ins");

await recovery.evaluate(() => {
  window.windhoverTest.holdSync = new Promise((resolve) => { window.releaseSync = resolve; });
});
await button.click();
await waitStatus("Syncing mail");
await recovery.context().setOffline(true);
await waitStatus("Offline");
await recovery.context().setOffline(false);
await waitStatus("Syncing mail");
assert.equal((await attempts()).length, 7, "only one request runs for a mailbox");
await recovery.evaluate(() => window.releaseSync());
await waitStatus("Synced just now");
assert.equal((await attempts()).length, 8, "one full check follows an interrupted request");
pass("reconnecting during a sync queues one recovery check");

await recovery.evaluate(() => {
  const fixture = JSON.parse(localStorage.getItem("windhover.mock.v1"));
  fixture.accounts.push({
    ...fixture.accounts[0],
    id: "work", label: "Work", email: "avery@work.example", username: "avery@work.example",
  });
  localStorage.setItem("windhover.mock.v1", JSON.stringify(fixture));
});
// Keep the test server reachable while simulating Windows reporting no connection at launch.
await recovery.addInitScript(() => {
  Object.defineProperty(navigator, "onLine", { configurable: true, value: false });
});
await recovery.reload({ waitUntil: "networkidle" });
await ready(recovery);
await waitStatus("Offline");
await recovery.clock.fastForward(3 * 60000);
assert.deepEqual(await attempts(), [], "cached mail opens without starting offline checks");
await problem("connection");
await recovery.evaluate(() => {
  delete navigator.onLine;
  window.dispatchEvent(new Event("online"));
});
await waitStatus("Sync interrupted");
await recovery.locator(".account-card").click();
await recovery.getByRole("menuitemradio", { name: /Work/ }).click();
await waitStatus("Synced just now");
await recovery.clock.fastForward(45000);
const calls = (id) => attempts().then((all) => all.filter((call) => call.accountId === id));
assert.equal((await calls("demo-personal")).length, 2);
assert.equal((await calls("work")).length, 1, "retry checks only the failed mailbox");
await recovery.clock.fastForward(90000);
assert.equal((await calls("work")).at(-1).inboxOnly, true, "healthy account keeps its schedule");
await recovery.context().close();
pass("offline startup and separate retry schedules for multiple mailboxes");

const history = await openApp();
await history.goto(baseUrl);
await ready(history);
const original = await history.locator(".message-header h1").textContent();
await history.evaluate(() => {
  window.windhoverTest.older = [
    Array.from({ length: 200 }, (_, i) => "Earlier message " + i),
    ["Oldest postcard"],
  ];
  window.windhoverTest.failHistory = true;
});
const older = history.getByRole("button", { name: "Load older mail" });
await older.click();
await history.getByText("Could not download older mail. Try again.").waitFor();
await history.evaluate(() => { window.windhoverTest.failHistory = false; });
await older.click();
await history.getByText("Earlier message 0", { exact: true }).waitFor();
assert.equal(await history.locator(".message-header h1").textContent(), original);
await older.click();
await history.getByText("No older mail").waitFor();
await history.getByText("Oldest postcard", { exact: true }).waitFor();
assert.equal(await hooks(history, () => window.windhoverTest.notified.length), 0);
await history.reload();
await ready(history);
await history.locator(".mail-scroll").evaluate((list) => { list.scrollTop = list.scrollHeight; });
await history.getByRole("button", { name: "Load older mail" }).waitFor();
await history.locator(".mail-scroll").evaluate((list) => { list.scrollTop = list.scrollHeight; });
await history.getByText("Oldest postcard", { exact: true }).waitFor();
assert.equal(await history.locator(".message-header h1").textContent(), original);
await chooseFolder(history, "Sent");
await history.keyboard.press("Control+k");
await history.locator(".palette input").fill("Oldest postcard");
await history.locator(".palette-item[data-message-id]").first().click();
await history.locator(".message-header h1", { hasText: "Oldest postcard" }).waitFor();
await history.context().close();
pass("older mail can be retried, stays cached and does not move the selection or notify");

assert.deepEqual(browserErrors, [], browserErrors.join("\n"));
await browser.close();
console.log(`\n${step} checks passed.`);
