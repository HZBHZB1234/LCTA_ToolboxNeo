import { test, expect, type Page } from "@playwright/test";

async function openApp(page: Page, active = "Original") {
  await page.addInitScript((active) => {
    const state = {
      version: "0.6.0",
      installed: active ? [active] : [],
      languages: [
        {
          id: "Neo_1",
          label: "Neo_1",
          report: {
            changed: 9,
            voices: 0,
            options: 7,
            labelsOnly: 2,
            skipped: 3,
          },
        },
      ],
      active,
      network: [],
      history: [],
      valid: true,
      root: "demo",
      memory: 0,
      stylePending: false,
      config: JSON.parse(localStorage.getItem("config") ?? "null") || {
        source: "au",
        theme: "dark",
        game: "demo",
        mode: "standard",
        lang: "kr",
        configured: true,
        style: { bubble: "original", skill_rate: 4, bubble_rate: 4 },
        auto_update: false,
        model: "original-model",
        progress_window: true,
      },
    };
    const calls: any[] = [];
    (window as any).calls = calls;
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async (cmd: string, { action, args }: any = {}) => {
        if (cmd !== "execute") return null;
        if (action === "snapshot") return structuredClone(state);
        if (action === "ready") return {};
        calls.push({ action, args: JSON.parse(JSON.stringify(args)) });
        if (action === "choose") return { path: "selected-game" };
        if (action === "save") {
          const patch = args.config;
          if (patch.game === "invalid") throw "无效的游戏目录";
          await new Promise((resolve) => setTimeout(resolve, 100));
          Object.assign(state.config, patch);
          localStorage.setItem("config", JSON.stringify(state.config));
          if (
            active &&
            (patch.style || "highlight" in patch || "spacing" in patch)
          )
            state.stylePending = true;
          return structuredClone(state);
        }
        if (action === "enhance") {
          state.stylePending = false;
          state.active = "Neo_1";
        }
        return {};
      },
    };
  }, active);
  await page.goto("/");
  return (name: string) =>
    page.locator("nav").getByText(name, { exact: true }).click();
}

test("自动合并设置，切页和重启后保留，保存不覆盖供应商", async ({ page }) => {
  const go = await openApp(page);
  await go("设置");
  await expect(page.getByText("保存设置")).toHaveCount(0);
  await page.getByLabel("外观").selectOption("light");
  await expect(page.locator("html")).toHaveAttribute("data-mode", "light");
  await page.getByLabel("翻译模式").selectOption("quality");
  await page.getByLabel("默认原文").selectOption("en");
  await go("启动器");
  await expect(page.getByText("保存启动配置")).toHaveCount(0);
  await page.getByText("开启预下载", { exact: true }).click();
  await page.getByLabel("启动前同步公告").check();
  await expect
    .poll(() =>
      page.evaluate(() => JSON.parse(localStorage.getItem("config") ?? "{}")),
    )
    .toMatchObject({
      theme: "light",
      mode: "quality",
      lang: "en",
      notice: true,
      preload: true,
      bundles: true,
      model: "original-model",
    });
  const calls = await page.evaluate(() => (window as any).calls);
  for (const { args } of calls) {
    expect(args.config).not.toHaveProperty("model");
    expect(args.config).not.toHaveProperty("source");
  }
  await page.reload();
  await go("设置");
  await expect(page.getByLabel("翻译模式")).toHaveValue("quality");
  await expect(page.getByLabel("默认原文")).toHaveValue("en");
  await go("启动器");
  await expect(page.getByLabel("启动前同步公告")).toBeChecked();
});

test("连续调整只生成一次增强副本", async ({ page }) => {
  const start = new Date("2026-01-01T00:00:00Z");
  await page.clock.install({ time: start });
  const go = await openApp(page);
  await go("文本增强");
  await page.clock.pauseAt(new Date(start.getTime() + 60000));
  await expect(
    page.getByText(/保存偏好|应用到当前汉化|本地文本替换/),
  ).toHaveCount(0);
  await page.getByLabel("气泡颜色").selectOption("gradient");
  const slider = page.getByRole("slider");
  await slider.evaluate((el: HTMLInputElement) => {
    for (const n of [3, 5, 7, 9]) {
      el.value = String(n);
      el.dispatchEvent(new Event("input", { bubbles: true }));
    }
  });
  await page.clock.runFor(2000);
  await page.clock.resume();
  await go("首页");
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as any).calls.filter((c: any) => c.action === "enhance")
            .length,
      ),
    )
    .toBe(1);
  await go("文本增强");
  await expect(page.getByText(/Neo_1/)).toBeVisible();
  await expect(
    page.getByText(/新增 7 项事件说明 · 2 项仅上色 · 3 项未改动/),
  ).toBeVisible();
  await expect(slider).toHaveValue("9");
  const config = await page.evaluate(() =>
    JSON.parse(localStorage.getItem("config")!),
  );
  expect(config.style.bubble_rate).toBe(9);
});

test("战斗文本预览同时显示关键词、数值、简写与指定警告", async ({ page }) => {
  const go = await openApp(page, "");
  await go("文本增强");
  const preview = page.locator(".style-preview");
  await expect(preview).toContainText("不低于3层");
  await expect(preview).not.toContainText("无效果的硬币");
  for (const label of [
    "技能、硬币与被动",
    "强调数值",
    "简写比较符号",
    "整理技能排版",
    "E.G.O 名称渐变与指定警告",
  ]) {
    await page.getByLabel(label).check();
  }
  await expect(preview).toContainText("烧伤≥3层，拼点威力+1(仅限首次)");
  await expect(preview.locator(".marked")).toHaveCount(3);
  await expect(preview.locator(".amount")).toHaveCount(2);
  await expect(preview).toContainText("无效果的硬币");
  await expect(preview.locator(".ego-sample b")).toHaveCount(2);
  await page.getByLabel("强调数值").uncheck();
  await expect(preview.locator(".amount")).toHaveCount(0);
  await expect(preview.locator(".marked")).toHaveCount(3);
});

test("没有汉化包时仅存偏好，目录校验失败可恢复", async ({ page }) => {
  const go = await openApp(page, "");
  await go("文本增强");
  await page.getByLabel("强调数值").check();
  await go("设置");
  const input = page.getByPlaceholder("LimbusCompany.exe 所在目录");
  await input.fill("invalid");
  await input.press("Enter");
  await expect(page.getByText("无效的游戏目录")).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => JSON.parse(localStorage.getItem("config") ?? "{}")),
    )
    .toMatchObject({ highlight: true, game: "demo" });
  await page.getByRole("button", { name: "选择", exact: true }).first().click();
  await expect(input).toHaveValue("selected-game");
  await expect
    .poll(() =>
      page.evaluate(() => JSON.parse(localStorage.getItem("config")!).game),
    )
    .toBe("selected-game");
  expect(
    await page.evaluate(() =>
      (window as any).calls.filter((c: any) => c.action === "enhance"),
    ),
  ).toHaveLength(0);
});
