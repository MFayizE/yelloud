import { expect, test } from "@playwright/test";
import { openApp, openPopup } from "./helpers.ts";

test.describe("Tray popup and status/update banners", () => {
  test("tray popup controls master level, mute, night mode, and per-app sliders", async ({ page }) => {
    await page.setViewportSize({ width: 306, height: 420 });
    const errors = await openPopup(page, "level=180");

    await expect(page.locator(".flyout-num")).toHaveText("180%");
    await expect(page.getByText("Discord")).toBeVisible();
    await expect(page.getByText("Google Chrome")).toBeVisible();

    await page.getByRole("button", { name: "Mute: Off" }).click();
    await expect(page.getByRole("button", { name: "Mute: On" })).toBeVisible();
    await expect(page.locator(".flyout-num")).toHaveText("0%");

    await page.getByRole("button", { name: "Night: Off" }).click();
    await expect(page.getByRole("button", { name: "Night: On" })).toBeVisible();

    await page.getByRole("button", { name: "Back to 100%" }).click();
    await expect(page.locator(".flyout-num")).toHaveText("100%");
    await expect(page.getByRole("button", { name: "Back to 100%" })).toBeDisabled();

    errors.assertNoErrors();
  });

  test("problem banner renders alert and resolves when fix action is clicked", async ({ page }) => {
    const errors = await openApp(page, "problem=Audio%20service%20stopped&fix=Repair");

    const alert = page.getByRole("alert");
    await expect(alert).toContainText("Audio service stopped");
    await alert.getByRole("button", { name: "Repair" }).click();
    await expect(alert).toBeHidden();

    errors.assertNoErrors();
  });

  test("update banner renders ready, progress, and dismissible states", async ({ page }) => {
    const errors = await openApp(page, "update=1.2.0&step=loading&percent=64");

    const status = page.getByRole("status");
    await expect(status).toContainText("Getting Yelloud 1.2.0");
    await expect(page.getByRole("progressbar", { name: "Download" })).toHaveAttribute("aria-valuenow", "64");

    await page.goto("/?update=1.2.0&step=ready");
    await expect(page.getByRole("status")).toContainText("Yelloud 1.2.0 is here");
    await page.getByRole("button", { name: "Not now" }).click();
    await expect(page.getByRole("status")).toBeHidden();

    errors.assertNoErrors();
  });
});
