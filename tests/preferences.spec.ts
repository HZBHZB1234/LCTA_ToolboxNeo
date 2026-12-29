import { test, expect, type Page } from "@playwright/test";

async function openApp(page: Page, active = "Original") {
  await page.addInitScript((active) => {
    const state = {
      version: "0.6.0",
      installed: active ? [active] : [],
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
          if ((window as any).holdWrite) {
            (window as any).holdWrite = false;
            await new Promise(
              (resolve) => ((window as any).releaseWrite = resolve),
            );
          }
          await new Promise((resolve) => setTimeout(resolve, 100));
          Object.assign(state.config, patch);
          if ((window as any).normalizeMode && patch.mode)
            state.config.mode = "standard";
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
  await expect(
    page.getByRole("status", { name: "增强应用状态" }),
  ).toContainText("Neo_1");
  await expect(slider).toHaveValue("9");
  const config = await page.evaluate(() =>
    JSON.parse(localStorage.getItem("config")!),
  );
  expect(config.style.bubble_rate).toBe(9);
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

test("旧配置默认简约，画布独立开关保留布局且不会自动启用", async ({ page }) => {
  const go = await openApp(page);
  const toggle = page.getByRole("checkbox", { name: "翻译工作台画布" });
  const studio = page.locator(".simple-desk");
  const board = page.locator(".network-field");
  const saved = () =>
    page.evaluate(
      () =>
        JSON.parse(localStorage.getItem("config") ?? "{}").translation_canvas,
    );
  await go("翻译工作台");
  await expect(studio).toBeVisible();
  await expect(board).toHaveCount(0);
  await expect(page.locator(".wires,.packet,.board-tools")).toHaveCount(0);
  expect(
    await page.evaluate(
      () =>
        performance
          .getEntriesByType("resource")
          .filter((e) => e.name.includes("/studio/Network.vue")).length,
    ),
  ).toBe(0);
  await go("设置");
  await expect(toggle).not.toBeChecked();
  await toggle.check();
  await go("翻译工作台");
  await expect(board).toBeVisible();
  const card = page.locator('[data-node="kr"]');
  await card.click({ button: "right" });
  await page.getByLabel("卡片名称").fill("保留的韩文卡片");
  await page.getByRole("button", { name: "完成", exact: true }).click();
  await expect.poll(saved).toBe(true);
  await page.reload();
  await go("翻译工作台");
  await expect(card).toContainText("保留的韩文卡片");
  await go("设置");
  await toggle.uncheck();
  await expect.poll(saved).toBe(false);
  const patch = await page.evaluate(() =>
    (window as any).calls
      .filter((x: any) => x.action === "save")
      .map((x: any) => x.args.config),
  );
  expect(patch).toEqual([{ translation_canvas: false }]);
  await page.reload();
  await go("翻译工作台");
  await expect(studio).toBeVisible();
  await expect(board).toHaveCount(0);
  await go("设置");
  await toggle.check();
  await go("翻译工作台");
  await expect(card).toContainText("保留的韩文卡片");
});

test("快速修改偏好后启动任务，最后一次编辑先于任务保存", async ({ page }) => {
  const go = await openApp(page);
  await go("设置");
  await page.getByLabel("默认原文").selectOption("en");
  await page.getByLabel("翻译模式").selectOption("quality");
  await page.getByRole("checkbox", { name: "翻译工作台画布" }).check();
  await go("翻译工作台");
  await page.getByRole("button", { name: "试用技能示例" }).click();
  await expect
    .poll(async () =>
      page.evaluate(() =>
        (window as any).calls.some((a: any) => a.action === "demo"),
      ),
    )
    .toBeTruthy();
  const calls = await page.evaluate(() => (window as any).calls);
  const index = calls.findIndex((c: any) => c.action === "demo");
  expect(
    Object.assign(
      {},
      ...calls
        .slice(0, index)
        .filter((c: any) => c.action === "save")
        .map((c: any) => c.args.config),
    ),
  ).toMatchObject({ translation_canvas: true, lang: "en", mode: "quality" });
});

test("保存过程中反向切换画布，落盘保留最后一次操作", async ({ page }) => {
  const go = await openApp(page);
  await go("设置");
  const toggle = page.getByRole("checkbox", { name: "翻译工作台画布" });
  await page.evaluate(() => ((window as any).holdWrite = true));
  await toggle.check();
  await page.waitForFunction(
    () => typeof (window as any).releaseWrite === "function",
  );
  await toggle.uncheck();
  await page.getByLabel("默认原文").selectOption("jp");
  await page.evaluate(() => (window as any).releaseWrite());
  await expect
    .poll(() =>
      page.evaluate(() => JSON.parse(localStorage.getItem("config") ?? "{}")),
    )
    .toMatchObject({ translation_canvas: false, lang: "jp" });
  await expect(page.locator(".autosave")).toHaveText("偏好自动保存");
  const saves = await page.evaluate(() =>
    (window as any).calls
      .filter((c: any) => c.action === "save")
      .map((c: any) => c.args.config),
  );
  expect(saves).toEqual([
    { translation_canvas: true },
    { translation_canvas: false, lang: "jp" },
  ]);
  await page.reload();
  await go("翻译工作台");
  await expect(page.locator(".simple-desk")).toBeVisible();
});
test("后端规范化偏好时只写一次，并同步显示最终取值", async ({ page }) => {
  const go = await openApp(page);
  await go("设置");
  await page.evaluate(() => ((window as any).normalizeMode = true));
  await page.getByLabel("翻译模式").selectOption("quality");
  await expect(page.getByLabel("翻译模式")).toHaveValue("standard");
  await expect(page.locator(".autosave")).toHaveText("偏好自动保存");
  await page.keyboard.press("Control+s");
  await page.getByRole("button", { name: "刷新", exact: true }).click();
  await expect(page.getByText("已刷新本地状态")).toBeVisible();
  expect(
    await page.evaluate(() =>
      (window as any).calls.filter((c: any) => c.action === "save"),
    ),
  ).toHaveLength(1);
});
