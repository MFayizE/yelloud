import { expect, test } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { launchYelloud } from "./tauri-fixture.ts";

const REPO_ROOT = path.resolve(import.meta.dirname, "..", "..", "..");

function workspaceVersion(): string {
  const cargoToml = readFileSync(path.join(REPO_ROOT, "Cargo.toml"), "utf8");
  const match = /^version = "([^"]+)"/m.exec(cargoToml);
  if (!match) throw new Error("Could not find version in Cargo.toml");
  return match[1];
}

test.describe("Tauri v2 Desktop E2E (real WebView2 + Rust IPC)", () => {
  test("cold starts cleanly, renders version, and searches embedded 8,850-entry headphones.bin", async () => {
    const app = await launchYelloud();
    try {
      const { page } = app;

      // Real Tauri IPC must be active (not browser pretend fallback).
      const hasTauri = await page.evaluate(() => "__TAURI_INTERNALS__" in window);
      expect(hasTauri).toBe(true);

      // Version in Settings must match Cargo.toml.
      await page.getByRole("button", { name: "Settings" }).click();
      await expect(page.locator(".brand-ver")).toHaveText(`v${workspaceVersion()}`);

      // Search the real bundled AutoEq database via Rust `find_headphones` command.
      await page.getByRole("button", { name: "Tone" }).click();
      await page.getByRole("button", { name: "Find yours" }).click();
      const dialog = page.getByRole("dialog", { name: "Find your headphones" });
      await expect(dialog).toBeVisible();

      const search = dialog.getByRole("searchbox", { name: "Search headphones" });
      await search.fill("HD 600");
      await expect(dialog.getByRole("button", { name: /Sennheiser HD 600/ }).first()).toBeVisible();

      await search.fill("WH-1000XM5");
      await expect(dialog.getByRole("button", { name: /Sony WH-1000XM5/ }).first()).toBeVisible();

      await page.keyboard.press("Escape");
      await expect(dialog).toBeHidden();

      expect(app.errors).toEqual([]);
    } finally {
      await app.close();
    }
  });

  test("persists real preferences to settings.json across full app restart", async () => {
    const first = await launchYelloud();
    const sharedDataDir = first.dataDir;
    try {
      const { page } = first;

      // Dismiss the first-run tray hint.
      const gotIt = page.getByRole("button", { name: "Got it" });
      if (await gotIt.isVisible()) {
        await gotIt.click();
        await expect(gotIt).toBeHidden();
      }

      // Change preferences in Settings.
      await page.getByRole("button", { name: "Settings" }).click();
      await page.getByRole("radio", { name: "Dark" }).click();
      await expect(page.locator("html")).toHaveClass(/cb-theme-dark/);

      const protect = page.getByRole("switch", { name: /Protect my ears/ });
      await protect.click();
      await expect(protect).toHaveAttribute("aria-checked", "true");

      const shortcuts = page.getByRole("switch", { name: /Keyboard shortcuts/ });
      await shortcuts.click();
      await expect(shortcuts).toHaveAttribute("aria-checked", "false");

      // Wait for the 1s autosave tick to flush all preference changes to settings.json.
      const settingsPath = path.join(sharedDataDir, "settings.json");
      await expect
        .poll(
          () => {
            if (!existsSync(settingsPath)) return "";
            const raw = readFileSync(settingsPath, "utf8");
            return raw.includes('"dark"') &&
              raw.includes('"protect_hearing": true') &&
              raw.includes('"shortcuts": false')
              ? "flushed"
              : raw;
          },
          { timeout: 6_000 },
        )
        .toBe("flushed");

      expect(first.errors).toEqual([]);
    } finally {
      await first.close({ keepDataDir: true });
    }

    // Relaunch against the same YELLOUD_DATA_DIR and verify full persistence.
    const second = await launchYelloud({ dataDir: sharedDataDir });
    try {
      const { page } = second;

      await expect(page.locator("html")).toHaveClass(/cb-theme-dark/);
      await expect(page.getByRole("button", { name: "Got it" })).toBeHidden();

      await page.getByRole("button", { name: "Settings" }).click();
      await expect(page.getByRole("radio", { name: "Dark" })).toHaveAttribute("aria-checked", "true");
      await expect(page.getByRole("switch", { name: /Protect my ears/ })).toHaveAttribute(
        "aria-checked",
        "true",
      );
      await expect(page.getByRole("switch", { name: /Keyboard shortcuts/ })).toHaveAttribute(
        "aria-checked",
        "false",
      );

      expect(second.errors).toEqual([]);
    } finally {
      await second.close();
    }
  });

  test("single-instance plugin prevents duplicate processes from crashing the running app", async () => {
    const app = await launchYelloud();
    try {
      // Launching a second copy should immediately forward focus and exit cleanly.
      const second = spawnSync(app.exe, [], {
        env: { ...process.env, YELLOUD_DATA_DIR: app.dataDir },
        timeout: 10_000,
      });
      expect(second.status).toBe(0);

      // Original window stays alive and responsive.
      await app.page.getByRole("button", { name: "Apps" }).click();
      await expect(app.page.locator(".cb-app-card.is-master")).toBeVisible();
      expect(app.errors).toEqual([]);
    } finally {
      await app.close();
    }
  });

  test("full-stack UI -> IPC -> SHM -> compiled yelloud_apo.dll audio boost verification", async () => {
    const harnessExe = process.env.YELLOUD_E2E_HARNESS_EXE;
    const apoDebugDll = process.env.YELLOUD_APO_DEBUG_DLL;
    test.skip(
      !harnessExe || !apoDebugDll,
      "Set YELLOUD_E2E_HARNESS_EXE and YELLOUD_APO_DEBUG_DLL to run Tier 2B full-stack UI->SHM->APO audio proof",
    );

    const testDeviceGuid = "{0E0E0E0E-1111-2222-3333-444444444444}";
    const shmFile = path.join(os.tmpdir(), `yelloud-fullstack-${Date.now()}.shm`);

    const app = await launchYelloud({
      exe: harnessExe,
      env: {
        YELLOUD_E2E_DEVICE: testDeviceGuid,
        YELLOUD_STATE_FILE: shmFile,
      },
    });
    try {
      const { page } = app;

      // Synthetic device should be picked up by the real Rust Booster.
      await expect(page.locator(".device-name")).toContainText("E2E Virtual Audio");

      // Boost volume to 250% via real UI button -> Tauri IPC -> Rust Booster -> ShmView.
      await page.getByRole("button", { name: "250%", exact: true }).click();
      await expect(page.locator(".cb-big-num")).toHaveText("250%");

      // Switch tone mode to Film via real UI.
      await page.getByRole("button", { name: "Tone" }).click();
      await page.getByRole("radio", { name: /Film/ }).click();
      await expect(page.getByRole("radio", { name: /Film/ })).toHaveAttribute("aria-checked", "true");

      // Wait for ShmView file to exist and receive the updated settings.
      await expect.poll(() => existsSync(shmFile), { timeout: 5_000 }).toBe(true);

      // Run the compiled-DLL audio verifier against the LIVE state file while Yelloud is running.
      const smokeExe = process.env.YELLOUD_DLL_SMOKE_EXE;
      const verify = smokeExe
        ? spawnSync(smokeExe, ["verify_live_shm_audio_boost", "--ignored", "--nocapture"], {
            cwd: REPO_ROOT,
            env: {
              ...process.env,
              YELLOUD_APO_DLL: apoDebugDll,
              YELLOUD_STATE_FILE: shmFile,
              YELLOUD_E2E_DEVICE: testDeviceGuid,
            },
            encoding: "utf8",
            timeout: 30_000,
          })
        : spawnSync(
            "cargo",
            [
              "test",
              "-p",
              "yelloud-apo",
              "--test",
              "dll_smoke",
              "verify_live_shm_audio_boost",
              "--",
              "--ignored",
              "--nocapture",
            ],
            {
              cwd: REPO_ROOT,
              env: {
                ...process.env,
                YELLOUD_APO_DLL: apoDebugDll,
                YELLOUD_STATE_FILE: shmFile,
                YELLOUD_E2E_DEVICE: testDeviceGuid,
              },
              encoding: "utf8",
              timeout: 60_000,
            },
          );
      expect(
        verify.status,
        `Live DLL audio proof failed:\nSTDOUT:\n${verify.stdout}\nSTDERR:\n${verify.stderr}`,
      ).toBe(0);

      expect(app.errors).toEqual([]);
    } finally {
      await app.close();
      rmSync(shmFile, { force: true });
    }
  });
});
