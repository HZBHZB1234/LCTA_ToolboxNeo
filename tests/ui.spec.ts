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
        config: {
          game: "E:/Games/Limbus Company",
          lang: "kr",
          theme: "dark",
          model: "",
          mode: "standard",
          timeout: 90,
          mods: true,
        },
        root: "AppData/LCTA_ToolboxNeo",
        valid: true,
        installed: ["LLC_zh-CN"],
        active: "LLC_zh-CN",
        packages: [],
        mods: [],
        enabled: [],
        network: [],
        history: [],
        memory: 0,
        steam: "neo.exe -launcher %command%",
      };
      Object.defineProperty(window, "__TAURI_INTERNALS__", {
        value: {
          invoke: async (cmd: string, params: any) => {
            if (cmd === "task") return null;
            if (params.action === "snapshot") return state;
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
            if (params.action === "save") state.config = params.args.config;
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
      "模组管理",
      "启动器",
      "工具",
      "任务中心",
      "设置",
    ]) {
      await page
        .locator("nav button")
        .filter({ hasText: new RegExp("^" + label + "$") })
        .click();
      await expect(page.locator("h1")).toBeVisible();
      expect(
        await page
          .locator("main")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      ).toBeTruthy();
    }
    await page.keyboard.press("Control+k");
    await page.getByPlaceholder("搜索页面和操作").fill("翻译工作台");
    await page.keyboard.press("Enter");
    await page.getByText("试用技能示例").click();
    await expect(page.locator("textarea")).toHaveValue("使本技能的硬币威力+1");
    await page.getByTitle("切换主题并保存").click();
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
          if (cmd === "launcher_close") cancel = true;
          if (cmd === "task")
            return { stage: "处理资源 5 / 12", percent: 42, cancel };
        },
      },
    });
  });
  await page.goto("/");
  await expect(page.getByText("处理资源 5 / 12")).toBeVisible();
  await page.screenshot({ path: "test-results/launcher.png" });
  await page.getByRole("button", { name: "取消启动" }).click();
  await expect(page.getByText("正在取消…")).toBeVisible();
});
test("download and update are confirmed separately", async ({ page }) => {
  await page.addInitScript(() => {
    const state = {
      version: "0.2.0",
      pendingVersion: "0.3.0",
      config: { theme: "light", timeout: 90 },
      bundles: {
        total: 16,
        missing: 2,
        time: 1,
        bytes: 1048576,
        unmapped: [],
        source: "测试清单",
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
  await page.locator("nav").getByText("工具", { exact: true }).click();
  await expect(page.getByText(/共 16 个远程包/)).toBeVisible();
  await page.getByRole("button", { name: "预下载", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("流量");
  await page.getByRole("dialog").getByText("取消").click();
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.getByText("重启安装 0.3.0").click();
  await expect(page.getByRole("dialog")).toContainText("旧版");
});
