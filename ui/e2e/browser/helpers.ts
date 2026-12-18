import { expect, type Page } from "@playwright/test";

/**
 * Tracks console errors and uncaught page errors for the duration of a test.
 * Call `assertNoErrors()` at the end of the test to fail on any runtime exception.
 */
export function watchPageErrors(page: Page) {
  const errors: string[] = [];
  page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
  page.on("console", (msg) => {
    if (msg.type() === "error") {
      errors.push(`console.error: ${msg.text()}`);
    }
  });
  return {
    assertNoErrors() {
      expect(errors, `Unexpected browser errors:\n${errors.join("\n")}`).toEqual([]);
    },
  };
}

export async function openApp(page: Page, query = "") {
  const watcher = watchPageErrors(page);
  await page.goto(query ? `/${query.startsWith("?") ? query : `?${query}`}` : "/");
  await expect(page.getByRole("navigation", { name: "Pages" })).toBeVisible();
  return watcher;
}

export async function openPopup(page: Page, query = "") {
  const watcher = watchPageErrors(page);
  await page.goto(
    query ? `/popup.html${query.startsWith("?") ? query : `?${query}`}` : "/popup.html",
  );
  await expect(page.getByRole("slider", { name: "Volume", exact: true })).toBeVisible();
  return watcher;
}
