import { test, expect } from "@playwright/test";
for (const [width, height] of [
  [1160, 770],
  [880, 610],
])
  test("main flows " + width, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const errors: string[] = [];
    page.on("pageerror", (e) => errors.push(e.message));
    await page.addInitScript(() => {
      const state = {
        version: "0.3.0",
        config: {
          game: "E:/Games/Limbus Company",
          lang: "kr",
          theme: "dark",
          model: "",
          mode: "standard",
          timeout: 90,
          source: "au",
          concurrency: 6,
          rpm: 0,
          tpm: 0,
          style: { bubble: "original", skill_rate: 4, bubble_rate: 4 },
          configured: false,
        },
        root: "AppData/LCTA_ToolboxNeo",
        valid: true,
        installed: ["LLC_zh-CN", "Neo_demo"],
        active: "LLC_zh-CN",
        languages: [
          { id: "LLC_zh-CN", label: "零协会 · 20261225", channel: "llc" },
          {
            id: "Neo_demo",
            label: "LCTAAU · 20261224",
            channel: "au",
            managed: true,
          },
        ],
        steamState: { state: "available", account: "2401" },
        fonts: ["example.ttf"],
        network: [],
        history: [],
        memory: 0,
        steam: "neo.exe -launcher %command%",
      };
      Object.defineProperty(window, "__TAURI_INTERNALS__", {
        value: {
          invoke: async (cmd: string, params: any) => {
            if (cmd === "task" || cmd === "dropped") return null;
            if (cmd === "mirror") return { phase: "login", settings: {}, game: {} };
            if (cmd === "game_enhancement_state")
              return {
                environment: {
                  gameDir: state.config.game, gameValid: true, gamePid: null,
                  gameAssemblySha256: null, loaders: [], nativeAvailable: false,
                  nativeEmbedded: false, nativePath: null, errors: [],
                },
                realEnabled: false,
                saved: {
                  display: { E01: false, E02: 100, E03: false, E04: null,
                    E07: { hud: false, status: false, clash: false, total_damage: false, presentation_frame: false },
                    E08: false, M01: false },
                  mods: {}, security: { X01: { mode: "off" } },
                },
                session: {
                  phase: "notRunning", active: null, error: null, stopErrors: [], restoreReceived: false,
                  feedback: {
                    receipts: {}, targets: { selected: null, allies: 0, enemies: 0 },
                    security: { counts: null, window_ms: null, jitter_ms: null },
                  },
                },
                hotkey: { enabled: false, registered: false, combination: "Ctrl+Alt+Backspace", reason: null, lastTriggeredAt: null },
                mods: [], security: { domains: [], rows: [] }, enhancements: [],
                skillZoomOnPercent: 60, hints: [], errors: [],
              };
            if (params.action === "snapshot") return structuredClone(state);
            if (params.action === "demo")
              return {
                file: "Skills_Example.json",
                sample: true,
                terms: 3,
                rows: [
                  {
                    label: "1/levelList/4",
                    kind: "技能",
                    en: "Coin Power +1",
                    cn: "使本技能的硬币威力+1",
                    issues: [],
                  },
                ],
              };
            if (params.action === "save")
              Object.assign(
                state.config,
                JSON.parse(JSON.stringify(params.args.config)),
              );
            if (params.action === "save")
              return { config: structuredClone(state.config) };
            return {};
          },
        },
      });
    });
    await page.goto("/");
    await expect(
      page.getByRole("button", { name: "启动游戏", exact: true }),
    ).toBeVisible();
    await page.screenshot({ path: "test-results/home-" + width + ".png" });
    for (const label of [
      "汉化管理",
      "翻译工作台",
      "文本增强",
      "启动器",
      "镜之种",
      "任务中心",
      "设置",
      "游戏增强",
    ]) {
      await page
        .locator("nav button")
        .filter({ hasText: new RegExp("^" + label + "$") })
        .click();
      await expect(page.locator("h1")).toBeVisible();
      await page.screenshot({
        path: "test-results/" + label + "-" + width + ".png",
      });
      expect(
        await page
          .locator("main")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      ).toBeTruthy();
    }
    await page.locator("nav").getByText("汉化管理").click();
    await expect(page.getByText("本地库")).toHaveCount(0);
    await page.getByRole("button", { name: "切换语言包" }).click();
    await expect(page.getByText("LCTAAU · 20261224")).toBeVisible();
    await page.getByRole("button", { name: "切换语言包" }).click();
    await page.getByRole("button", { name: /OurPlay 趣味/ }).click();
    await expect(page.getByText("转换手机 ZIP")).toBeVisible();
    await page.screenshot({ path: "test-results/packages-" + width + ".png" });
    await page.getByText("本地包", { exact: true }).click();
    await expect(page.getByRole("button", { name: "获取汉化" })).toHaveCount(0);
    await page.locator("nav").getByText("启动器").click();
    await expect(
      page.getByText(/启动时补齐游戏资源和韩、英、日原文/),
    ).toBeVisible();
    await expect(
      page.getByText("启动前更新汉化").locator("../..").locator("input"),
    ).toBeEnabled(); // Browsing an offline source must not change the installed online package.

    await expect(page.getByText("首次下载", { exact: false })).toHaveCount(0);
    await page.getByText("开启预下载", { exact: true }).click();
    await expect(page.getByText("关闭预下载", { exact: true })).toBeVisible();
    await page.getByText("设置 Steam 启动项").click();
    await expect(page.getByText(/确认最近使用的 Steam 账号/)).toBeVisible();
    await page.getByText("手动设置", { exact: true }).click();
    await expect(page.getByLabel("启动命令")).toBeVisible();
    await page.keyboard.press("Control+k");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByRole("button", { name: /搜索/ })).toHaveCount(0);
    await page.locator("nav").getByText("翻译工作台").click();
    await expect(page.getByText("试用技能示例")).toHaveCount(0);
    await page.getByText("高级设置 · 自定义翻译源").click();
    await page.getByText("试用技能示例").click();
    await expect(page.locator("textarea")).toHaveValue("使本技能的硬币威力+1");
    await page.getByTitle("切换主题").click();
    await expect(page.locator("html")).toHaveAttribute("data-mode", "light");
    await page.screenshot({ path: "test-results/workbench-" + width + ".png" });
    expect(errors).toEqual([]);
  });

test("standalone launcher shows progress and cancellation", async ({
  page,
}) => {
  await page.setViewportSize({ width: 545, height: 365 });
  await page.addInitScript(() => {
    let cancel = false;
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        metadata: { currentWindow: { label: "launcher" } },
        invoke: async (cmd: string) => {
          if (cmd === "launch_session") return new Promise(() => {});
          if (cmd === "plugin:window|close") cancel = true;
          if (cmd === "task")
            return { stage: "处理资源 5 / 12", percent: 42, cancel };
        },
      },
    });
  });
  await page.goto("/");
  await expect(page.getByText("处理资源 5 / 12")).toBeVisible();
  const controls = page.getByRole("group", { name: "窗口控制" });
  await expect(controls.getByRole("button")).toHaveCount(2);
  await expect(controls.getByTitle("最小化")).toBeVisible();
  await expect(controls.getByTitle("关闭窗口")).toBeVisible();
  await page.screenshot({ path: "test-results/launcher.png" });
  await page.getByRole("button", { name: "取消启动" }).click();
  await expect(page.getByText("正在取消…")).toBeVisible();
});
test("downloads require confirmation and update controls are absent from settings", async ({
  page,
}) => {
  await page.addInitScript(() => {
    const state = {
      version: "0.2.0",
      config: { theme: "light", timeout: 90 },
      bundles: {
        total: 16,
        missing: 2,
        time: 1,
        bytes: 1048576,
        unmapped: [],
        source: "测试清单",
        catalogReused: true,
        written: 3,
        elapsedMs: 4500,
        downloadMs: 4000,
        transfer: { received: 8388608, peak: 4, splits: 1, retries: 2 },
      },
      packages: [],
      enabled: [],
      installed: [],
      mods: [],
      network: [],
      history: [],
    };
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (_cmd: string, params: any) =>
          params.action === "snapshot" ? state : {},
      },
    });
  });
  await page.goto("/");
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.getByText("资源与其他工具").click();
  await expect(page.getByText(/共 16 个远程包/)).toBeVisible();
  const report = page.locator(".bundleReport");
  await expect(report).toContainText("测试清单（版本未变）");
  await expect(report).toContainText("2.00 MiB/s");
  await expect(report).toContainText("总耗时 4.5 秒");
  await expect(report).toContainText(
    /峰值并发 4\s+分段完成\s*1 个\s+重试\s*2 次/,
  );
  await page.getByRole("button", { name: "预下载", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("流量");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await expect(
    page.getByText(/软件更新|清单地址|导入本地更新|检查并下载/),
  ).toHaveCount(0);
});

for (const [choice, expected] of [
  ["安装", "apply_update"],
  ["忽略", ""],
  ["不再提示该版本", "skip_update"],
]) {
  test("新版提示 · " + choice, async ({ page }) => {
    await page.addInitScript(() => {
      const actions: unknown[] = [];
      (window as any).actions = actions;
      (window as any).__TAURI_INTERNALS__ = {
        invoke: async (cmd: string, { action, args }: any = {}) => {
          if (cmd !== "execute") return null;
          if (action === "snapshot")
            return {
              version: "0.6.0",
              config: { theme: "light" },
              installed: [],
              history: [],
              network: [],
            };
          if (action === "ready") return { updateVersion: "0.7.0" };
          actions.push({ action, args });
          return null;
        },
      };
    });
    await page.goto("/");
    const modal = page.getByRole("dialog", { name: "发现新版本" });
    await expect(modal).toContainText("0.7.0");
    await expect(modal.getByRole("button")).toHaveCount(3);
    await expect(page.getByTitle("切换主题")).toBeHidden();
    await page.getByTitle("最小化").click({ trial: true });
    await page.getByTitle("关闭窗口").click({ trial: true });
    await page.keyboard.press("Escape");
    await expect(modal).toBeVisible();
    await modal.getByRole("button", { name: choice, exact: true }).click();
    await expect(modal).toBeHidden();
    await page.locator("nav").getByText("设置", { exact: true }).click();
    expect(await page.evaluate(() => (window as any).actions)).toEqual(
      expected ? [{ action: expected, args: { id: "0.7.0" } }] : [],
    );
  });
}
