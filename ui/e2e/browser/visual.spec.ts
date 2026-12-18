import { expect, test, type Page } from "@playwright/test";
import { openApp, openPopup } from "./helpers.ts";

// Baselines are captured on Linux Chromium (`ubuntu-latest`) to prevent cross-OS font-hinting
// false positives. Run locally on Windows/macOS with `RUN_VISUAL_SNAPSHOTS=1`.
test.skip(
  process.platform !== "linux" && !process.env.RUN_VISUAL_SNAPSHOTS,
  "Visual regression snapshots run on Linux CI (set RUN_VISUAL_SNAPSHOTS=1 to run locally)",
);

test.use({ reducedMotion: "reduce" });

async function settle(page: Page) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(document.getAnimations().map((a) => a.finished.catch(() => {})));
  });
}

test.describe("Visual regression snapshots (Light & Dark)", () => {
  for (const theme of ["light", "dark"] as const) {
    test(`Level page (${theme})`, async ({ page }) => {
      const errors = await openApp(page, `level=240&theme=${theme}`);
      await settle(page);
      await expect(page).toHaveScreenshot(`level-${theme}.png`, {
        animations: "disabled",
        maxDiffPixelRatio: 0.015,
      });
      errors.assertNoErrors();
    });

    test(`Apps page (${theme})`, async ({ page }) => {
      const errors = await openApp(page, `level=180&theme=${theme}`);
      await page.getByRole("button", { name: "Apps" }).click();
      await settle(page);
      await expect(page).toHaveScreenshot(`apps-${theme}.png`, {
        animations: "disabled",
        maxDiffPixelRatio: 0.015,
      });
      errors.assertNoErrors();
    });

    test(`Tone page (${theme})`, async ({ page }) => {
      const errors = await openApp(page, `mode=laptop&eq=1&theme=${theme}`);
      await page.getByRole("button", { name: "Tone" }).click();
      await settle(page);
      await expect(page).toHaveScreenshot(`tone-${theme}.png`, {
        animations: "disabled",
        maxDiffPixelRatio: 0.015,
      });
      errors.assertNoErrors();
    });

    test(`Settings page (${theme})`, async ({ page }) => {
      const errors = await openApp(page, `week=0.34&theme=${theme}`);
      await page.getByRole("button", { name: "Settings" }).click();
      await settle(page);
      await expect(page).toHaveScreenshot(`settings-${theme}.png`, {
        animations: "disabled",
        maxDiffPixelRatio: 0.015,
      });
      errors.assertNoErrors();
    });

    test(`Tray popup (${theme})`, async ({ page }) => {
      await page.setViewportSize({ width: 306, height: 400 });
      const errors = await openPopup(page, `level=200&theme=${theme}`);
      await settle(page);
      await expect(page).toHaveScreenshot(`popup-${theme}.png`, {
        animations: "disabled",
        maxDiffPixelRatio: 0.015,
      });
      errors.assertNoErrors();
    });
  }

  test("Equalizer and Headphones modal sheets (dark)", async ({ page }) => {
    const errors = await openApp(page, "eq=1&guess=770nc&theme=dark");
    await page.getByRole("button", { name: "Tone" }).click();

    await page.getByRole("button", { name: "Draw a curve" }).click();
    await expect(page.getByRole("dialog", { name: "Equalizer" })).toBeVisible();
    await settle(page);
    await expect(page).toHaveScreenshot("sheet-equalizer-dark.png", {
      animations: "disabled",
      maxDiffPixelRatio: 0.015,
    });
    await page.keyboard.press("Escape");

    await page.getByRole("button", { name: "Find yours" }).click();
    await expect(page.getByRole("dialog", { name: "Find your headphones" })).toBeVisible();
    await settle(page);
    await expect(page).toHaveScreenshot("sheet-headphones-dark.png", {
      animations: "disabled",
      maxDiffPixelRatio: 0.015,
    });

    errors.assertNoErrors();
  });
});
