import { resolve } from "node:path";
import { chromium } from "playwright-core";
import { build } from "vite";

// Measures the work of cleaning large generated messages in Google Chrome.
// Pass `--source path/to/sanitize.ts` to measure another copy of the module.

const executablePath =
  process.env.WINDHOVER_BROWSER ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const option = process.argv.indexOf("--source");
if (option !== -1 && !process.argv[option + 1]) throw new Error("--source needs a file path");
const source = option === -1 ? "src/lib/sanitize.ts" : process.argv[option + 1];
const RUNS = 15;

const bundle = await build({
  configFile: false,
  logLevel: "error",
  // Lets a copy outside the project use the same installed sanitizer.
  resolve: { alias: { dompurify: resolve("node_modules/dompurify/dist/purify.es.mjs") } },
  build: {
    write: false,
    lib: { entry: resolve(source), formats: ["iife"], name: "WindhoverSanitize" },
  },
});
const script = [bundle].flat()[0].output[0].code;

const text = "Synthetic planning notes for the example team, with nothing private in them. ";
const plain = Array.from(
  { length: 6000 },
  (_, index) =>
    `<div class="line"><p id="p${index}">${text}<b>${index}</b> <a href="https://site.example/${index}">open</a></p></div>`,
).join("");
const designed =
  "<html><head><style>.cell { color: #333 }</style></head><body bgcolor=\"#fafafa\">" +
  Array.from(
    { length: 2500 },
    (_, index) =>
      `<table width="600" cellpadding="0"><tr><td style="padding:8px;font:14px Arial"><table width="100%"><tr>` +
      `<td><img src="https://images.example/${index}.png" width="80"></td>` +
      `<td class="cell" style="color:#444">${text}<a href="https://site.example/${index}">open</a></td>` +
      "</tr></table></td></tr></table>",
  ).join("") +
  "</body></html>";

const median = (values) => values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)];
const browser = await chromium.launch({ executablePath, headless: true });
const report = [];
try {
  for (const [name, html] of Object.entries({ plain, designed })) {
    const page = await browser.newPage();
    await page.addScriptTag({ content: script });
    const cdp = await page.context().newCDPSession(page);
    const heap = async () => {
      const { usedSize, embedderHeapUsedSize } = await cdp.send("Runtime.getHeapUsage");
      return usedSize + embedderHeapUsedSize;
    };
    await page.evaluate((message) => { window.message = message; }, html);

    // Text passed through the HTML parser and serializer, counted separately
    // so the counters cannot slow the timed runs.
    const work = await page.evaluate(() => {
      const count = { parses: 0, parsedChars: 0, serializedChars: 0 };
      const parse = DOMParser.prototype.parseFromString;
      DOMParser.prototype.parseFromString = function (input, type) {
        count.parses += 1;
        count.parsedChars += String(input).length;
        return parse.call(this, input, type);
      };
      const restore = ["innerHTML", "outerHTML"].map((key) => {
        const property = Object.getOwnPropertyDescriptor(Element.prototype, key);
        Object.defineProperty(Element.prototype, key, {
          ...property,
          get() {
            const value = property.get.call(this);
            count.serializedChars += value.length;
            return value;
          },
        });
        return () => Object.defineProperty(Element.prototype, key, property);
      });
      window.WindhoverSanitize.sanitizeEmail(window.message, false);
      DOMParser.prototype.parseFromString = parse;
      restore.forEach((undo) => undo());
      return count;
    });

    const times = [];
    const nodes = [];
    const memory = [];
    for (let run = 0; run < RUNS + 3; run += 1) {
      await cdp.send("HeapProfiler.collectGarbage");
      const nodesBefore = (await cdp.send("Memory.getDOMCounters")).nodes;
      const memoryBefore = await heap();
      const elapsed = await page.evaluate(() => {
        const start = performance.now();
        window.WindhoverSanitize.sanitizeEmail(window.message, false);
        return performance.now() - start;
      });
      const memoryAfter = await heap();
      const nodesAfter = (await cdp.send("Memory.getDOMCounters")).nodes;
      if (run < 3) continue; // Warm-up.
      times.push(elapsed);
      memory.push((memoryAfter - memoryBefore) / 1024 / 1024);
      nodes.push(nodesAfter - nodesBefore);
    }
    report.push({
      message: name,
      inputChars: html.length,
      ...work,
      medianMs: Number(median(times).toFixed(1)),
      minMs: Number(Math.min(...times).toFixed(1)),
      maxMs: Number(Math.max(...times).toFixed(1)),
      // Before collection. The browser may collect some of it during a run.
      medianUncollectedNodes: median(nodes),
      medianUncollectedMiB: Number(median(memory).toFixed(1)),
    });
    await page.close();
  }
} finally {
  await browser.close();
}
console.log(JSON.stringify({ source, runs: RUNS, report }, null, 2));
