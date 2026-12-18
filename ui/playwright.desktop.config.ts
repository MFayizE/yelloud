import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e/desktop",
  fullyParallel: false,
  workers: 1,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 1 : 0,
  timeout: 60_000,
  expect: {
    timeout: 15_000,
  },
  reporter: process.env.CI
    ? [
        ["github"],
        ["html", { open: "never", outputFolder: "playwright-report/desktop" }],
        ["junit", { outputFile: "test-results/desktop-junit.xml" }],
      ]
    : [["list"], ["html", { open: "never", outputFolder: "playwright-report/desktop" }]],
  use: {
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
});
