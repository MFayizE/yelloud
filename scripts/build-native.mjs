// Builds the APO and its helper for the platform Tauri is bundling for, and stages them in
// ui/src-tauri/native, where tauri.conf.json picks them up. `cargo build` and `cargo test` of the
// app need these files to exist too, so run this once after a fresh checkout.

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1].trim();
const target = process.env.TAURI_ENV_TARGET_TRIPLE || process.argv[2] || host;
const cross = target !== host;

const args = ["build", "--release", "--locked", "-p", "yelloud-apo", "-p", "yelloud-helper"];
if (cross) args.push("--target", target);
execFileSync("cargo", args, { cwd: root, stdio: "inherit" });

const built = join(root, "target", ...(cross ? [target] : []), "release");
const staged = join(root, "ui", "src-tauri", "native");
mkdirSync(staged, { recursive: true });
for (const file of ["yelloud_apo.dll", "yelloud-helper.exe"]) {
  copyFileSync(join(built, file), join(staged, file));
}
console.log(`Staged native files for ${target}`);
