import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

// Exercise the embedded page in isolation. Never load a live provider or contact a client.
async function openPage(
  page: Page,
  provider: "google" | "apple",
  expiresIn = 60_000,
) {
  const html = readFileSync(
    resolve(
      test.info().config.rootDir,
      "../src-tauri/src/mirror/browser_page.html",
    ),
    "utf8",
  )
    .replaceAll("__CLIENT__", "LCTA Neo")
    .replaceAll("__PROVIDER__", provider)
    .replace("__NONCE__", "test")
    .replace("__EXPIRES_AT__", String(Date.now() + expiresIn));
  const posts: string[] = [];
  await page.route("**/*", async (route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.hostname === "www.gstatic.com") {
      return route.fulfill({
        contentType: "text/javascript",
        headers: { "Access-Control-Allow-Origin": "*" },
        body: `
          export function initializeApp() {}
          export function initializeAuth() {}
          export function signOut() {}
          export class GoogleAuthProvider { id = "google"; }
          export class OAuthProvider {
            constructor(id) { this.id = id; }
            addScope() {}
          }
          export function signInWithPopup(auth, provider) {
            const calls = document.body.dataset;
            calls.opened = (calls.opened || "") + provider.id + ";";
            return new Promise((resolve, reject) => {
              window.addEventListener("blocked", () => reject({ code: "auth/popup-blocked" }), { once: true });
              window.addEventListener("done", () => resolve({ user: { refreshToken: "fixture" } }), { once: true });
            });
          }
        `,
      });
    }
    if (url.origin !== "http://localhost:38412") return route.abort();
    if (url.pathname === "/")
      return route.fulfill({
        contentType: "text/html; charset=utf-8",
        body: html,
      });
    posts.push(
      url.pathname === "/token"
        ? request.postDataJSON().provider
        : url.pathname,
    );
    return route.fulfill({ json: { ok: true } });
  });
  await page.goto("http://localhost:38412/");
  return posts;
}

for (const provider of ["google", "apple"] as const) {
  test(`automatically opens only ${provider} and retries the same provider`, async ({
    page,
  }) => {
    const posts = await openPage(page, provider);
    const id = provider === "apple" ? "apple.com;" : "google;";
    await expect(page.locator("body")).toHaveAttribute("data-opened", id);
    await expect(page.locator("main button:visible")).toHaveText(["取消授权"]);
    await page.evaluate(() => window.dispatchEvent(new Event("blocked")));
    const name = provider === "apple" ? "Apple" : "Google";
    await expect(page.locator("main button:visible")).toHaveText([
      `继续使用 ${name} 登录`,
      "取消授权",
    ]);
    await page.getByRole("button", { name: `继续使用 ${name} 登录` }).click();
    await expect(page.locator("body")).toHaveAttribute("data-opened", id + id);
    await page.evaluate(() => window.dispatchEvent(new Event("done")));
    await expect(page.getByRole("heading")).toHaveText("授权已提交");
    expect(posts).toEqual([provider]);
  });
}

test("cancellation wins over a late popup result", async ({ page }) => {
  const posts = await openPage(page, "apple");
  await expect(page.locator("body")).toHaveAttribute(
    "data-opened",
    "apple.com;",
  );
  await page.getByRole("button", { name: "取消授权" }).click();
  await expect(page.getByRole("heading")).toHaveText("授权已取消");
  await page.evaluate(() => window.dispatchEvent(new Event("done")));
  await expect(page.getByRole("heading")).toHaveText("授权已取消");
  expect(posts).toEqual(["/cancel"]);
});

test("an expired page never opens a popup", async ({ page }) => {
  const posts = await openPage(page, "google", -1000);
  await expect(page.getByRole("heading")).toHaveText("授权已过期");
  await expect(page.locator("body")).not.toHaveAttribute("data-opened");
  expect(posts).toEqual([]);
});
