import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  timeout: 90_000,
  use: {
    baseURL: "http://localhost:3005",
    headless: true,
    viewport: { width: 1580, height: 1020 },
  },
  webServer: {
    command: "./node_modules/.bin/next start -p 3005",
    url: "http://localhost:3005",
    reuseExistingServer: false,
    timeout: 60_000,
  },
});
