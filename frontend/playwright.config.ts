import { defineConfig } from "@playwright/test";
import type { CatalogOptions } from "./e2e/fixtures";

export default defineConfig<{}, CatalogOptions>({
  testDir: "./e2e",
  projects: [
    { name: "integration" },
    { name: "ui", use: { mockApi: true, serviceWorkers: "block" } },
  ],
  use: {
    browserName: "chromium",
    channel: process.platform === "win32" ? "chrome" : undefined,
    trace: "retain-on-failure",
  },
});
