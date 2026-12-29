import { test, expect } from "@playwright/test";

test("安装、增量补译与用户确认启用是三个独立阶段", async ({ page }) => {
  await page.setViewportSize({ width: 1160, height: 770 });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript(() => {
    const state: any = {
      version: "0.6.0",
      active: "LLC_zh-CN",
      valid: true,
      installed: ["LLC_zh-CN"],
      languages: [{ id: "LLC_zh-CN", label: "零协会", channel: "llc" }],
      root: "demo",
      fonts: [],
      network: [],
      history: [],
      memory: 0,
      config: {
        theme: "light",
        configured: true,
        source: "llc",
        game: "game",
        mode: "standard",
        lang: "kr",
        model: "test-model",
        style: { bubble: "original", skill_rate: 4, bubble_rate: 4 },
      },
      services: {
        accounts: [
          {
            id: "x",
            kind: "custom",
            name: "本机测试",
            model: "test-model",
            models: [],
            prices: {},
            favorites: [],
            concurrency: 1,
          },
        ],
        active: "x",
        catalog: [],
      },
    };
    const log: any[] = [];
    (window as any).actions = log;
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async (cmd: string, { action, args }: any = {}) => {
        if (cmd !== "execute") return null;
        if (action === "snapshot") return structuredClone(state);
        if (action === "ready") return {};
        log.push({ action, args: JSON.parse(JSON.stringify(args)) });
        if (action === "fetch") {
          state.active = "Neo_installed";
          state.languages.push({
            id: state.active,
            label: "LCTAAU 20261225",
            channel: "au",
            managed: true,
          });
          state.installed.push(state.active);
          state.config.source = args.source;
        }
        if (action === "scan")
          state.gaps = {
            active: state.active,
            count: 5,
            changed: 1,
            skipped: 0,
            files: [
              { name: "KR_Skills.json", count: 4 },
              { name: "KR_UI.json", count: 1 },
            ],
          };
        if (action === "batch") {
          state.generated = "Patch_1";
          state.canApply = true;
          return {
            file: "Skills.json",
            rows: [],
            terms: 0,
            batchResult: { generated: true, finished: 2, issues: 0 },
          };
        }
        if (action === "install") {
          state.active = "Neo_patch";
          state.languages.push({
            id: state.active,
            label: "LCTAAU 已补译",
            managed: true,
          });
          state.gaps = null;
          state.generated = null;
          state.canApply = false;
        }
        return {};
      },
    };
  });
  await page.goto("/");
  const go = (name: string) =>
    page.locator("nav").getByText(name, { exact: true }).click();
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true });
  await go("汉化管理");
  await button("LCTAAU").click();
  await button("下载并启用").click();
  await expect(page.getByRole("dialog")).toContainText("LCTAAU");
  await button("继续").click();
  await expect(
    page.locator("main").getByText("LCTAAU 20261225", { exact: true }),
  ).toBeVisible();
  await go("翻译工作台");
  await expect(page.getByText("选择目录")).toHaveCount(0);
  await button("扫描差异").click();
  await expect(page.getByText(/发现 5 处/)).toBeVisible();
  await button("补译并生成汉化包").click();
  await expect(page.getByRole("dialog")).toContainText("test-model");
  await button("继续").click();
  await expect(button("启用补译包")).toBeVisible();
  await expect(page.locator("textarea")).toHaveCount(0);
  await button("选择范围 · 2 份").click();
  await expect(page.getByRole("dialog")).toContainText("KR_UI.json");
  await button("关闭").click();
  await expect(button("启用补译包")).toBeVisible();
  await expect(
    page.locator("main").getByText("LCTAAU 20261225", { exact: true }),
  ).toBeVisible();
  await button("启用补译包").click();
  await button("继续").click();
  await expect(
    page.locator("main").getByText("LCTAAU 已补译", { exact: true }),
  ).toBeVisible();
  const calls = await page.evaluate(() => (window as any).actions);
  expect(calls.map((x: any) => x.action)).toEqual([
    "fetch",
    "scan",
    "batch",
    "install",
  ]);
  expect(calls[0].args.source).toBe("au");
  expect(calls[2].args.files).toEqual(["KR_Skills.json", "KR_UI.json"]);
  expect(calls[3].args.id).toBe("@generated");
  await go("文本增强");
  await expect(page.getByText(/本地文本替换|导入规则/)).toHaveCount(0);
  await expect(page.getByLabel("简写比较符号")).toBeVisible();
  await page.getByLabel("气泡颜色").selectOption("gradient");
  await expect(page.getByText("气泡渐变强度")).toBeVisible();
  await expect(page.getByText(/调爪|蓝奏云/)).toHaveCount(0);
  expect(errors).toEqual([]);
});
