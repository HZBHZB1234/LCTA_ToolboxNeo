import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "./tests",
  workers: 1,
  timeout: 90000,
  use: {
    baseURL: "http://127.0.0.1:4178",
    launchOptions: { executablePath: process.env.NEO_CHROME },
  },
  webServer: {
    command: process.env.NEO_TEST_DIST
      ? "node node_modules/vite/bin/vite.js preview --host 127.0.0.1 --port 4178 --strictPort"
      : "node node_modules/vite/bin/vite.js --host 127.0.0.1 --port 4178 --strictPort",
    url: "http://127.0.0.1:4178",
    timeout: 120000,
  },
});
