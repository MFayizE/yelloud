import { chromium, expect, type Browser, type Page } from "@playwright/test";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const REPO_ROOT = path.resolve(import.meta.dirname, "..", "..", "..");

export function resolveYelloudExe(): string {
  const candidates = [
    process.env.YELLOUD_EXE,
    path.join(REPO_ROOT, "target", "x86_64-pc-windows-msvc", "release", "yelloud.exe"),
    path.join(REPO_ROOT, "target", "release", "yelloud.exe"),
    path.join(REPO_ROOT, "target", "x86_64-pc-windows-msvc", "debug", "yelloud.exe"),
    path.join(REPO_ROOT, "target", "debug", "yelloud.exe"),
  ].filter((p): p is string => Boolean(p));

  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  throw new Error(
    `Could not find yelloud.exe. Set YELLOUD_EXE or build first. Checked:\n${candidates.join("\n")}`,
  );
}

async function getFreePort(): Promise<number> {
  return await new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const addr = server.address();
      if (!addr || typeof addr === "string") {
        server.close();
        reject(new Error("Failed to allocate TCP port"));
        return;
      }
      const port = addr.port;
      server.close(() => resolve(port));
    });
  });
}

async function waitForCdp(port: number, proc: ChildProcess, timeoutMs = 25_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (proc.exitCode !== null) {
      throw new Error(`yelloud.exe exited early with code ${proc.exitCode} before CDP became ready`);
    }
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) return;
    } catch {
      // WebView2 is still starting up.
    }
    await new Promise((r) => setTimeout(r, 250));
  }
  throw new Error(`Timed out after ${timeoutMs}ms waiting for WebView2 CDP on port ${port}`);
}

async function waitForMainPage(browser: Browser, timeoutMs = 20_000): Promise<Page> {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    for (const ctx of browser.contexts()) {
      for (const page of ctx.pages()) {
        const url = page.url();
        if (url && !url.includes("popup.html") && url !== "about:blank") {
          return page;
        }
      }
    }
    await new Promise((r) => setTimeout(r, 200));
  }
  throw new Error("Timed out waiting for Yelloud main WebView2 page");
}

function safeRm(dir: string): void {
  try {
    rmSync(dir, { recursive: true, force: true, maxRetries: 3, retryDelay: 200 });
  } catch {
    // WebView2 may briefly hold a lock on sqlite files on Windows after termination.
  }
}

const WEBVIEW2_POLICY_KEY =
  "HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge\\WebView2\\AdditionalBrowserArguments";

/**
 * WebView2 Runtime v150+ ignores `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` in elevated processes
 * (such as GitHub Actions `windows-latest` runners), but honors the HKLM policy key.
 * Returns a cleanup callback if the policy was written (best-effort; skipped when non-elevated).
 */
function setElevatedWebView2Args(args: string): () => void {
  if (process.platform !== "win32") return () => {};
  const add = spawnSync("reg", ["add", WEBVIEW2_POLICY_KEY, "/v", "*", "/t", "REG_SZ", "/d", args, "/f"], {
    stdio: "ignore",
  });
  if (add.status !== 0) return () => {};
  return () => {
    spawnSync("reg", ["delete", WEBVIEW2_POLICY_KEY, "/v", "*", "/f"], { stdio: "ignore" });
  };
}
function killProcessTree(pid: number | undefined): void {
  if (!pid) return;
  if (process.platform === "win32") {
    spawnSync("taskkill", ["/F", "/T", "/PID", String(pid)], { stdio: "ignore" });
  } else {
    try {
      process.kill(pid, "SIGKILL");
    } catch {
      // Already exited.
    }
  }
}

export interface RunningApp {
  exe: string;
  dataDir: string;
  webViewDir: string;
  browser: Browser;
  page: Page;
  errors: string[];
  close: (options?: { keepDataDir?: boolean }) => Promise<void>;
}

export async function launchYelloud(options?: {
  exe?: string;
  dataDir?: string;
  env?: Record<string, string>;
}): Promise<RunningApp> {
  const exe = options?.exe ?? resolveYelloudExe();
  const dataDir = options?.dataDir ?? mkdtempSync(path.join(os.tmpdir(), "yelloud-e2e-data-"));
  const webViewDir = mkdtempSync(path.join(os.tmpdir(), "yelloud-e2e-wv2-"));
  const port = await getFreePort();
  const browserArgs = process.env.CI
    ? `--remote-debugging-port=${port} --disable-gpu`
    : `--remote-debugging-port=${port}`;
  const clearPolicy = setElevatedWebView2Args(browserArgs);

  const child = spawn(exe, [], {
    env: {
      ...process.env,
      YELLOUD_DATA_DIR: dataDir,
      WEBVIEW2_USER_DATA_FOLDER: webViewDir,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: browserArgs,
      ...options?.env,
    },
    stdio: "pipe",
  });

  const stderr: string[] = [];
  child.stderr?.on("data", (d) => stderr.push(String(d)));

  let browser: Browser | undefined;
  try {
    await waitForCdp(port, child);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
    const page = await waitForMainPage(browser);

    const errors: string[] = [];
    page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
    page.on("console", (msg) => {
      if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
    });

    await expect(page.getByRole("navigation", { name: "Pages" })).toBeVisible({ timeout: 20_000 });

    return {
      exe,
      dataDir,
      webViewDir,
      browser,
      page,
      errors,
      async close(closeOpts) {
        try {
          await browser?.close();
        } catch {
          // Ignore CDP disconnect errors during shutdown.
        }
        killProcessTree(child.pid);
        clearPolicy();
        // Allow Windows file handles to settle before removing temp folders.
        await new Promise((r) => setTimeout(r, 300));
        safeRm(webViewDir);
        if (!closeOpts?.keepDataDir) {
          safeRm(dataDir);
        }
      },
    };
  } catch (err) {
    try {
      await browser?.close();
    } catch {
      // Ignore.
    }
    killProcessTree(child.pid);
    clearPolicy();
    await new Promise((r) => setTimeout(r, 300));
    safeRm(webViewDir);
    if (!options?.dataDir) {
      safeRm(dataDir);
    }
    throw new Error(
      `${err instanceof Error ? err.message : String(err)}\nStderr:\n${stderr.join("")}`,
    );
  }
}
