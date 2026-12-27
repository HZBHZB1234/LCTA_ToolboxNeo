import { defineConfig } from "@playwright/test";
export default defineConfig({
  testDir: "./tests",
  workers: 1,
  timeout: 35000,
  use: {
    baseURL: "http://127.0.0.1:4178",
    launchOptions: { executablePath: process.env.NEO_CHROME },
  },
  webServer: {
    command: "npm run dev -- --port 4178 --strictPort",
    url: "http://127.0.0.1:4178",
    timeout: 60000,
  },
});
