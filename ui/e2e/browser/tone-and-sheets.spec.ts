import { expect, test } from "@playwright/test";
import { openApp } from "./helpers.ts";

test.describe("Tone, Headphones, and Equalizer sheets", () => {
  test("switches sound modes via click and arrow keys and toggles Night mode", async ({ page }) => {
    const errors = await openApp(page, "mode=laptop");
    await page.getByRole("button", { name: "Tone" }).click();

    const smallSpeakers = page.getByRole("radio", { name: /Small speakers/ });
    const film = page.getByRole("radio", { name: /Film/ });
    await expect(smallSpeakers).toHaveAttribute("aria-checked", "true");

    await film.click();
    await expect(film).toHaveAttribute("aria-checked", "true");

    // Keyboard arrow navigation inside the radiogroup.
    await film.focus();
    await page.keyboard.press("ArrowRight");
    await expect(page.getByRole("radio", { name: /Speech/ })).toHaveAttribute("aria-checked", "true");

    const nightSwitch = page.getByRole("switch", { name: /Night mode/ });
    await expect(nightSwitch).toHaveAttribute("aria-checked", "false");
    await nightSwitch.click();
    await expect(nightSwitch).toHaveAttribute("aria-checked", "true");

    errors.assertNoErrors();
  });

  test("headphones sheet searches, selects, compares, removes, and restores focus on Escape", async ({ page }) => {
    const errors = await openApp(page, "guess=770nc");
    await page.getByRole("button", { name: "Tone" }).click();

    const findBtn = page.getByRole("button", { name: "Find yours" });
    await findBtn.click();

    const dialog = page.getByRole("dialog", { name: "Find your headphones" });
    await expect(dialog).toBeVisible();
    await expect(page.locator(".cb-nav-wrap")).toHaveAttribute("inert", "");

    // Guess card is shown before search.
    await expect(dialog.getByText("JBL Live 770NC?")).toBeVisible();

    const search = dialog.getByRole("searchbox", { name: "Search headphones" });
    await search.fill("HD 600");
    await dialog.getByRole("button", { name: /Sennheiser HD 600/ }).click();

    await expect(dialog.getByText("Measured by Oratory1990")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Hold to hear it without" })).toBeVisible();

    // Remove active tuning.
    await dialog.getByRole("button", { name: "Remove" }).click();
    await expect(dialog.getByRole("button", { name: "Remove" })).toBeHidden();

    // Non-matching search shows friendly guidance.
    await search.fill("NonexistentModel9999");
    await expect(dialog.getByText(/Nothing under that name/)).toBeVisible();

    // Escape closes the modal and returns focus to opener button.
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(findBtn).toBeFocused();

    errors.assertNoErrors();
  });

  test("equalizer sheet adjusts bands, saves and deletes custom curves, and resets flat", async ({ page }) => {
    const errors = await openApp(page);
    await page.getByRole("button", { name: "Tone" }).click();

    await page.getByRole("button", { name: "Draw a curve" }).click();
    const dialog = page.getByRole("dialog", { name: "Equalizer" });
    await expect(dialog).toBeVisible();

    const resetBtn = dialog.getByRole("button", { name: "Reset flat" });
    await expect(resetBtn).toBeDisabled();

    // Raise 64 Hz band via keyboard slider.
    const band64 = dialog.getByRole("slider", { name: "64 Hz" });
    await band64.focus();
    await page.keyboard.press("PageUp");
    await page.keyboard.press("PageUp");
    await expect(band64).toHaveAttribute("aria-valuenow", "6");
    await expect(resetBtn).toBeEnabled();

    // Save the curve.
    await dialog.getByLabel("Name of the curve").fill("Punchy Bass");
    await dialog.getByRole("button", { name: "Keep" }).click();
    await expect(dialog.getByRole("button", { name: "Punchy Bass", exact: true })).toBeVisible();

    // Reset flat and re-apply saved curve.
    await resetBtn.click();
    await expect(band64).toHaveAttribute("aria-valuenow", "0");
    await dialog.getByRole("button", { name: "Punchy Bass", exact: true }).click();
    await expect(band64).toHaveAttribute("aria-valuenow", "6");

    // Delete saved curve.
    await dialog.getByRole("button", { name: "Delete Punchy Bass" }).click();
    await expect(dialog.getByRole("button", { name: "Punchy Bass", exact: true })).toBeHidden();

    await dialog.getByRole("button", { name: "Done" }).click();
    await expect(dialog).toBeHidden();

    errors.assertNoErrors();
  });
});
