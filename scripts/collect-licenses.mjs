// Collects the full license text of everything that ends up in the app into
// one file, which the installer puts next to it.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const out = "src-tauri/target/THIRD_PARTY_LICENSES.txt";
const TARGET = "x86_64-pc-windows-msvc";

// Published without a license file. The text comes from the project itself, or
// from a package that carries the same one.
const elsewhere = {
  "alloc-stdlib": { from: "alloc-no-stdlib" },
  selectors: { from: "cssparser" },
  "stop-token": { from: "async-channel" },
  "webview2-com": { file: "scripts/licenses/webview2-com.txt" },
  "webview2-com-macros": { file: "scripts/licenses/webview2-com.txt" },
  "webview2-com-sys": { file: "scripts/licenses/webview2-com.txt" },
};

const isLicense = (name) => /^(licen[sc]e|copying|notice|unlicense|copyright)/i.test(name);

function textsIn(folder) {
  return readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && isLicense(entry.name))
    .map((entry) => readFileSync(path.join(folder, entry.name), "utf8"));
}

function rustPackages() {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET, "--manifest-path", "src-tauri/Cargo.toml"],
      { encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "ignore"] },
    ),
  );
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const used = new Set();
  const visit = (id) => {
    if (used.has(id)) return;
    used.add(id);
    // `null` is a normal dependency; build and test tools are not shipped.
    for (const dep of nodes.get(id).deps) {
      if (dep.dep_kinds.some((entry) => entry.kind === null)) visit(dep.pkg);
    }
  };
  visit(metadata.resolve.root);
  used.delete(metadata.resolve.root);
  return metadata.packages
    .filter((entry) => used.has(entry.id))
    .map((entry) => ({
      name: entry.name,
      version: entry.version,
      license: entry.license ?? "see text",
      source: entry.repository ?? `https://crates.io/crates/${entry.name}`,
      texts: textsIn(path.dirname(entry.manifest_path)),
    }));
}

function interfacePackages() {
  const lock = JSON.parse(readFileSync("package-lock.json", "utf8")).packages;
  return Object.entries(lock)
    .filter(([folder, entry]) => folder && !entry.dev && !folder.includes("/@types/"))
    .map(([folder, entry]) => {
      const name = folder.replace(/^.*node_modules\//, "");
      if (!existsSync(folder)) throw new Error(`${name} is not installed. Run npm ci first.`);
      return {
        name,
        version: entry.version,
        license: entry.license ?? "see text",
        source: `https://www.npmjs.com/package/${name}`,
        texts: textsIn(folder),
      };
    });
}

const rust = rustPackages();
for (const entry of rust) {
  if (entry.texts.length > 0) continue;
  const known = elsewhere[entry.name];
  if (!known) throw new Error(`No license text for ${entry.name}. Add it to scripts/collect-licenses.mjs.`);
  entry.texts = known.file
    ? [readFileSync(known.file, "utf8")]
    : (rust.find((other) => other.name === known.from)?.texts ?? []);
}
const packages = [
  ...interfacePackages(),
  ...rust,
  {
    name: "Microsoft Edge WebView2 SDK (loader)",
    version: "",
    license: "BSD-3-Clause",
    source: "https://www.nuget.org/packages/Microsoft.Web.WebView2",
    texts: [readFileSync("scripts/licenses/webview2-sdk.txt", "utf8")],
  },
].sort((a, b) => a.name.localeCompare(b.name));

// Many packages share a text word for word, so each is printed once.
const groups = new Map();
for (const entry of packages) {
  if (entry.texts.length === 0) throw new Error(`No license text for ${entry.name}.`);
  for (const text of entry.texts) {
    const clean = text.replace(/\r\n/g, "\n").trim();
    const key = clean.replace(/\s+/g, " ");
    if (!groups.has(key)) groups.set(key, { text: clean, users: [] });
    const users = groups.get(key).users;
    const label = `${entry.name} ${entry.version}`.trim();
    if (!users.includes(label)) users.push(label);
  }
}

const line = "=".repeat(78);
const parts = [
  "Windhover includes the open source packages below. Windhover itself is under\nthe MIT License; see LICENSE.txt.",
  packages.map((entry) => `${`${entry.name} ${entry.version}`.trim()} - ${entry.license}\n  ${entry.source}`).join("\n"),
  ...[...groups.values()].map(({ text, users }) => `${line}\nUsed by: ${users.join(", ")}\n${line}\n\n${text}`),
];
mkdirSync(path.dirname(out), { recursive: true });
writeFileSync(out, `${parts.join("\n\n")}\n`.replace(/\n/g, "\r\n"), "utf8");
console.log(`Wrote ${out}: ${packages.length} packages, ${groups.size} license texts.`);
