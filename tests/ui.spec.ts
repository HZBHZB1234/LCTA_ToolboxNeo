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
