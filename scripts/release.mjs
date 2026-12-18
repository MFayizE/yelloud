// Prepares what a release needs besides the installers: the text about it, taken from CHANGELOG.md,
// and latest.json, which tells installed apps about it.
//
// node scripts/release.mjs 1.0.1 <folder with the installers and their .sig files>

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [version, folder] = process.argv.slice(2);
const PAGE = "https://github.com/MFayizE/yelloud/releases/download";
const INSTALLERS = {
  "windows-x86_64": "Yelloud-Setup-x64.exe",
  "windows-aarch64": "Yelloud-Setup-arm64.exe",
};

const changes = readFileSync("CHANGELOG.md", "utf8").replace(/\r\n/g, "\n").split(/^## /m);
const entry = changes.find((e) => e.split(/\s/, 1)[0] === version);
if (!entry) throw new Error(`CHANGELOG.md says nothing about ${version}`);
const notes = entry.slice(entry.indexOf("\n")).trim();

const platforms = {};
for (const [platform, file] of Object.entries(INSTALLERS)) {
  const signature = readFileSync(join(folder, `${file}.sig`), "utf8").trim();
  // Guardrail: verify the Minisign trusted comment binds this exact version (required by
  // `requireSignedVersion: true` in tauri.conf.json).
  const decoded = Buffer.from(signature, "base64").toString("utf8");
  const trusted = decoded.split("\n").find((line) => line.startsWith("trusted comment:"));
  if (!trusted || !trusted.includes(`\tversion:${version}`)) {
    throw new Error(`${file}.sig is missing signed version:${version} in trusted comment`);
  }
  platforms[platform] = { signature, url: `${PAGE}/v${version}/${file}` };
}
const latest = { version, notes, pub_date: new Date().toISOString(), platforms };
writeFileSync(join(folder, "latest.json"), JSON.stringify(latest, null, 2));
writeFileSync("notes.md", `${notes}\n`);
console.log(notes);
