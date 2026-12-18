import { expect, test } from "@playwright/test";
import { openApp } from "./helpers.ts";

test.describe("Apps page", () => {
  test("displays per-app levels, adjusts individual app via keyboard, and syncs all", async ({ page }) => {
    const errors = await openApp(page, "level=150");
    await page.getByRole("button", { name: "Apps" }).click();

    await expect(page.locator(".cb-app-card.is-master")).toContainText("Everything else");
    await expect(page.getByText("Discord")).toBeVisible();
    await expect(page.getByText("Google Chrome")).toBeVisible();

    // Give Spotify its own level via keyboard on its slider.
    const spotifySlider = page.getByRole("slider", { name: "Volume of Spotify" });
    await spotifySlider.focus();
    await page.keyboard.press("PageUp");
    await expect(spotifySlider).toHaveAttribute("aria-valuenow", "175");
    await expect(page.getByRole("button", { name: "Sync Spotify back to Everything" })).toBeVisible();

    // Sync all returns every app to master and updates the master card title.
    await page.getByRole("button", { name: "Sync all" }).click();
    await expect(page.locator(".cb-app-card.is-master")).toContainText("Everything");
    await expect(page.getByRole("button", { name: "Sync all" })).toBeHidden();
    await expect(page.getByRole("slider", { name: "Volume of Discord" })).toHaveAttribute("aria-valuenow", "150");

    errors.assertNoErrors();
  });

  test("shows empty hint when no programs have played audio yet", async ({ page }) => {
    const errors = await openApp(page, "noapps=1");
    await page.getByRole("button", { name: "Apps" }).click();

    await expect(page.getByText("Programs appear here once they play something.")).toBeVisible();
    await expect(page.locator(".cb-app-card.is-master")).toContainText("Everything");

    errors.assertNoErrors();
  });
});
