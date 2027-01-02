import { expect, test } from "@playwright/test";

test("工作台使用游戏原文，资源扫描区分原文和资源包", async ({ page }) => {
  await page.addInitScript(() => {
    const calls: unknown[] = [];
    (window as any).sourceCalls = calls;
    const status = {
      valid: true,
      version: "0.6.0",
      config: { theme: "light", game: "C:\\Game", lang: "kr" },
      installed: [],
      history: [],
      network: [],
      cache: "legacy",
      bundles: {
        source: "在线清单",
        total: 1673,
        missing: 0,
        bytes: 0,
        time: 1,
        unmapped: [],
      },
      originals: { time: 1, message: "官方原文需补齐 16 个文件（983.66 KiB）" },
    };
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (cmd: string, { action, args }: any = {}) => {
          if (cmd !== "execute") return null;
          if (action === "snapshot") return status;
          calls.push([action, args]);
          if (action === "open" && args.id === "notice")
            return { file: "noticeDetail_1_KR_1.json", rows: [], terms: 0 };
          return {};
        },
      },
    });
  });
  await page.goto("/");
  await page.getByRole("button", { name: /预下载原文/ }).click();
  await expect(page.getByRole("dialog")).toContainText("不改动汉化包");
  await page.keyboard.press("Escape");
  await page.locator("nav").getByText("翻译工作台", { exact: true }).click();
  await page.getByText("高级设置 · 自定义翻译源").click();
  await expect(page.getByText("缓存原文", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/默认从游戏目录的 Localize/)).toBeVisible();
  await page.getByRole("button", { name: "打开原文", exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).sourceCalls))
    .toContainEqual(["open", {}]);
  await page.getByRole("button", { name: "本地公告翻译" }).click();
  await expect(page.getByText("noticeDetail_1_KR_1.json")).toBeVisible();
  await page.getByRole("button", { name: "输出目录" }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).sourceCalls))
    .toContainEqual(["folder", { id: "notices" }]);
  await page.getByRole("button", { name: "同步游戏原文" }).click();
  await expect(page.getByRole("dialog")).toContainText("不改动汉化包");
  await page.keyboard.press("Escape");
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.getByText("资源与其他工具").click();
  await expect(page.getByText(/共 1673 个远程包/)).toBeVisible();
  await expect(page.getByText(/原文需补齐 16 个文件/)).toBeVisible();
  await page.getByRole("button", { name: "预下载", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("官方原文");
});
