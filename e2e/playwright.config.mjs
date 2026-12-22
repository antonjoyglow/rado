import { defineConfig } from "@playwright/test";

const port = Number(process.env.RADO_E2E_PORT ?? "1430");
if (!Number.isInteger(port) || port < 1 || port > 65535) {
  throw new Error("Invalid RADO_E2E_PORT. Expected an integer between 1 and 65535.");
}

export default defineConfig({
  testDir: ".",
  testMatch: "*.spec.js",
  testIgnore: "webview2/**",
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? [["list"], ["github"]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    viewport: { width: 480, height: 640 },
  },
  webServer: {
    // The built app, not the dev server: a cold dev server can re-optimize dependencies and reload pages mid-test.
    command: `npx vite build && npx vite preview --host 127.0.0.1 --port ${port} --strictPort`,
    cwd: "..",
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
  },
  outputDir: "../test-results",
});
