// Collects the licenses of everything that ends up in the app, in one file next to it. Their
// authors ask for nothing more than that.

import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const OURS = ["yelloud", "yelloud-apo", "yelloud-helper"];
const BUNDLED_SCRIPTS = ["svelte", "@tauri-apps/api"];

function textsIn(folder) {
  const files = readdirSync(folder).filter((f) => /^(licen[cs]e|copying|notice|unlicense)/i.test(f));
  return files.flatMap((f) => {
    try {
      return [readFileSync(join(folder, f), "utf8").replace(/\r\n/g, "\n").trim()];
    } catch {
      return []; // A folder of that name.
    }
  });
}

const args = ["metadata", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"];
const options = { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 };
const { packages, resolve } = JSON.parse(execFileSync("cargo", args, options));
const byId = new Map(packages.map((p) => [p.id, p]));
const needs = new Map(resolve.nodes.map((n) => [n.id, n.deps]));

const used = new Set();
const open = packages.filter((p) => OURS.includes(p.name)).map((p) => p.id);
while (open.length) {
  const id = open.pop();
  if (used.has(id)) continue;
  used.add(id);
  const real = needs.get(id).filter((d) => d.dep_kinds.some((k) => k.kind === null));
  open.push(...real.map((d) => d.pkg));
}

const parts = [...used]
  .map((id) => byId.get(id))
  .filter((p) => p.source)
  .map((p) => ({ ...p, folder: dirname(p.manifest_path) }));
for (const name of BUNDLED_SCRIPTS) {
  const folder = join(root, "ui", "node_modules", name);
  const about = JSON.parse(readFileSync(join(folder, "package.json"), "utf8"));
  const repository = about.repository?.url ?? about.repository;
  parts.push({ name, version: about.version, license: about.license, repository, folder });
}
parts.sort((a, b) => a.name.localeCompare(b.name));

// Most share the same few texts, so each is printed once, below the list of those who use it.
const users = new Map();
for (const part of parts) {
  for (const text of textsIn(part.folder)) users.set(text, [...(users.get(text) ?? []), part.name]);
}
const line = "-".repeat(80);
const list = parts.map((p) => `${p.name} ${p.version}  (${p.license})  ${p.repository ?? ""}`.trim());
const texts = [...users].map(([text, names]) => `${line}\n${names.join(", ")}\n${line}\n\n${text}\n`);
const intro = "Yelloud is built with these libraries. Thank you to everyone who works on them.";

const target = join(root, "ui", "src-tauri", "licenses");
mkdirSync(target, { recursive: true });
writeFileSync(join(target, "Libraries.txt"), [intro, "", ...list, "", ...texts].join("\n"));
console.log(`Credited ${parts.length} libraries`);
