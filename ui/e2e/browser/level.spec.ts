import { expect, test } from "@playwright/test";
import { openApp } from "./helpers.ts";

test.describe("Level page", () => {
  test("quick-jump presets, tick buttons, and Back to 100% update master level", async ({ page }) => {
    const errors = await openApp(page, "level=150");

    const slider = page.getByRole("slider", { name: "Volume" });
    await expect(slider).toHaveAttribute("aria-valuenow", "150");
    await expect(page.locator(".cb-big-num")).toHaveText("150%");

    await page.getByRole("button", { name: "250%", exact: true }).click();
    await expect(slider).toHaveAttribute("aria-valuenow", "250");
    await expect(page.locator(".cb-big-num")).toHaveText("250%");

    await page.getByRole("button", { name: "Set volume to 350 percent" }).click();
    await expect(slider).toHaveAttribute("aria-valuenow", "350");
    await expect(page.locator(".cb-big-num")).toHaveText("350%");

    const backBtn = page.getByRole("button", { name: "Back to 100%" });
    await expect(backBtn).toBeEnabled();
    await backBtn.click();
    await expect(slider).toHaveAttribute("aria-valuenow", "100");
    await expect(backBtn).toBeDisabled();

    errors.assertNoErrors();
  });

  test("slider supports keyboard steps, Home/End, mute (M), and double-click reset", async ({ page }) => {
    const errors = await openApp(page, "level=100");
    const slider = page.getByRole("slider", { name: "Volume" });

    await slider.focus();
    await page.keyboard.press("ArrowUp");
    await expect(slider).toHaveAttribute("aria-valuenow", "105");

    await page.keyboard.press("PageUp");
    await expect(slider).toHaveAttribute("aria-valuenow", "130");

    await page.keyboard.press("End");
    await expect(slider).toHaveAttribute("aria-valuenow", "500");

    await page.keyboard.press("m");
    await expect(slider).toHaveAttribute("aria-valuenow", "0");
    await expect(page.locator(".db-readout")).toHaveText("MUTED");

    await page.keyboard.press("m");
    await expect(slider).toHaveAttribute("aria-valuenow", "500");

    await page.keyboard.press("Home");
    await expect(slider).toHaveAttribute("aria-valuenow", "0");

    await slider.dblclick();
    await expect(slider).toHaveAttribute("aria-valuenow", "100");

    errors.assertNoErrors();
  });

  test("A/B Compare pauses boost and changing volume automatically resumes", async ({ page }) => {
    const errors = await openApp(page, "level=250");

    await page.getByRole("button", { name: "A/B Compare" }).click();
    await expect(page.locator(".cb-big-num")).toHaveText("100%");
    await expect(page.getByRole("button", { name: "Resume Boost" })).toBeVisible();
    await expect(page.locator(".cb-status-pill")).toContainText("Paused");

    // Picking a preset while paused resumes boosting immediately.
    await page.getByRole("button", { name: "400%", exact: true }).click();
    await expect(page.locator(".cb-big-num")).toHaveText("400%");
    await expect(page.getByRole("button", { name: "A/B Compare" })).toBeVisible();
    await expect(page.locator(".cb-status-pill")).toContainText("Active");

    errors.assertNoErrors();
  });

  test("shows close-to-tray hint and hearing ease notice when active", async ({ page }) => {
    const errors = await openApp(page, "level=200&hint=1&eased=-4");

    await expect(page.getByText("Turned down 4 dB to protect your ears")).toBeVisible();
    await expect(page.getByText(/Close anytime/)).toBeVisible();

    await page.getByRole("button", { name: "Got it" }).click();
    await expect(page.getByText(/Close anytime/)).toBeHidden();

    errors.assertNoErrors();
  });
});
