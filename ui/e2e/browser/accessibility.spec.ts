import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { openApp, openPopup } from "./helpers.ts";

test.use({ reducedMotion: "reduce" });

async function expectAccessible(page: import("@playwright/test").Page, label: string) {
  await page.evaluate(async () => {
    await Promise.all(document.getAnimations().map((a) => a.finished.catch(() => {})));
  });
  const results = await new AxeBuilder({ page })
    .withTags(["wcag2a", "wcag2aa"])
    .analyze();
  const criticalOrSerious = results.violations.filter(
    (v) => v.impact === "critical" || v.impact === "serious",
  );
  expect(
    criticalOrSerious,
    `Accessibility violations (${label}):\n${JSON.stringify(criticalOrSerious, null, 2)}`,
  ).toEqual([]);
}

test.describe("Accessibility and responsive layout", () => {
  for (const theme of ["light", "dark"] as const) {
    test(`zero serious/critical WCAG AA violations across all pages (${theme})`, async ({ page }) => {
      const errors = await openApp(page, `theme=${theme}&level=180&eq=1`);
      await expectAccessible(page, `Level (${theme})`);

      for (const tab of ["Apps", "Tone", "Settings"] as const) {
        await page.getByRole("button", { name: tab }).click();
        await expectAccessible(page, `${tab} (${theme})`);
      }

      // Check sheets too.
      await page.getByRole("button", { name: "Tone" }).click();
      await page.getByRole("button", { name: "Find yours" }).click();
      await expectAccessible(page, `Headphones sheet (${theme})`);
      await page.keyboard.press("Escape");

      await page.getByRole("button", { name: "Draw a curve" }).click();
      await expectAccessible(page, `Equalizer sheet (${theme})`);
      await page.keyboard.press("Escape");

      errors.assertNoErrors();
    });
  }

  test("tray popup passes accessibility and minimum/wide viewports have no horizontal overflow", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 306, height: 420 });
    const popupErrors = await openPopup(page, "theme=dark&level=200");
    await expectAccessible(page, "Tray popup (dark)");
    popupErrors.assertNoErrors();

    for (const size of [
      { width: 320, height: 480 },
      { width: 368, height: 608 },
      { width: 720, height: 700 },
    ]) {
      await page.setViewportSize(size);
      const errors = await openApp(page, "level=200");
      for (const tab of ["Level", "Apps", "Tone", "Settings"] as const) {
        await page.getByRole("button", { name: tab }).click();
        const overflow = await page.evaluate(
          () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
        );
        expect(overflow, `${tab} at ${size.width}x${size.height} overflowed horizontally`).toBeLessThanOrEqual(1);
      }
      errors.assertNoErrors();
    }
  });
});
