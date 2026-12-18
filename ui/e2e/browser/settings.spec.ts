import { expect, test } from "@playwright/test";
import { openApp } from "./helpers.ts";

test.describe("Settings page", () => {
  test("toggles switches, changes appearance theme, and displays hearing dose", async ({ page }) => {
    const errors = await openApp(page, "week=0.95&theme=light");
    await page.getByRole("button", { name: "Settings" }).click();

    // Hearing dose shows 95% warning state.
    await expect(page.locator(".ear-pct")).toHaveText("95%");

    // Toggle Protect my ears.
    const protect = page.getByRole("switch", { name: /Protect my ears/ });
    await expect(protect).toHaveAttribute("aria-checked", "false");
    await protect.click();
    await expect(protect).toHaveAttribute("aria-checked", "true");

    // Toggle Keyboard shortcuts dims the shortcuts list.
    const shortcuts = page.getByRole("switch", { name: /Keyboard shortcuts/ });
    await expect(shortcuts).toHaveAttribute("aria-checked", "true");
    await shortcuts.click();
    await expect(shortcuts).toHaveAttribute("aria-checked", "false");
    await expect(page.locator(".shortcuts-list")).toHaveClass(/dimmed/);

    // Switch theme to Dark and verify root class + colorScheme update.
    await page.getByRole("radio", { name: "Dark" }).click();
    await expect(page.locator("html")).toHaveClass(/cb-theme-dark/);
    await expect(page.locator("html")).toHaveCSS("color-scheme", "dark");

    await page.getByRole("radio", { name: "Light" }).click();
    await expect(page.locator("html")).not.toHaveClass(/cb-theme-dark/);
    await expect(page.locator("html")).toHaveCSS("color-scheme", "light");

    errors.assertNoErrors();
  });
});
