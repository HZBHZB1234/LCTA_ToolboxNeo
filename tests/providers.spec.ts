import { test, expect, type Page } from "@playwright/test";
import catalog from "../crates/engine/src/providers/catalog.json" with { type: "json" };
async function openSettings(page: Page) {
  await page.addInitScript((catalog) => {
    const state: any = {
      version: "0.5.0",
      config: {
        game: "",
        source: "au",
        theme: "dark",
        timeout: 90,
        lang: "kr",
        model: "",
        mode: "standard",
        concurrency: 6,
        presets: [],
      },
      valid: false,
      active: "",
      root: "data",
      installed: [],
      packages: [],
      fonts: [],
      network: [],
      history: [],
      memory: 0,
      services: { catalog, accounts: [], active: "" },
      byAccount: [],
    };
    const models = [
      {
        id: "deepseek-v4-flash",
        name: "DeepSeek V4 Flash",
        context: 1024000,
        reasoning: true,
        json: true,
        other: false,
      },
      { id: "bge-embedding", name: "Embedding", other: true },
      { id: "deepseek-v4-pro", name: "DeepSeek V4 Pro", other: false },
    ];
    const api = state.services;
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (cmd: string, params: any) => {
          if (cmd !== "execute") return null;
          if (params.action === "snapshot") {
            if ((window as any).holdNextSnapshot) {
              (window as any).holdNextSnapshot = false;
              await new Promise<void>((resolve) => {
                (window as any).resumeSnapshot = resolve;
              });
            }
            return JSON.parse(JSON.stringify(state));
          }
          if (params.action !== "provider") return {};
          const a = params.args;
          const p = api.accounts.find((p: any) => p.id === a.id);
          if (a.op === "probe") {
            if (a.profile.kind === "custom")
              throw Error("HTTP 404 · 请手动填写模型 ID");
            return { models, updated: Date.now(), latency: 32 };
          }
          if (a.op === "save") {
            const profile = JSON.parse(JSON.stringify(a.profile));
            if (!profile.id) {
              profile.id = "id-" + api.accounts.length;
              api.accounts.push(profile);
            } else
              api.accounts[
                api.accounts.findIndex((p: any) => p.id === profile.id)
              ] = profile;
            profile.hasKey = !!a.secret || (!!profile.hasKey && !a.clear);
            if (a.activate) api.active = profile.id;
          }
          if (a.op === "fallback") {
            api.fallback = a.enabled;
            api.backups = a.backups;
          }
          if (a.op === "activate") {
            api.active = a.id;
            p.model = a.model;
          }
          if (a.op === "favorite") p.favorites.push(a.model);
          if (a.op === "delete") {
            api.accounts = api.accounts.filter((v: any) => v.id !== a.id);
            if (api.active === a.id) api.active = "";
          }
          if (a.op === "test") {
            if (!a.confirmed) throw Error("missing confirmation");
            return {
              cn: "对目标施加2层流血",
              issues: [],
              input: 99,
              output: 10,
              ms: 31,
              first: 15,
            };
          }
          state.config.model =
            api.accounts.find((v: any) => v.id === api.active)?.model || "";
          return {};
        },
      },
    });
  }, catalog);
  await page.goto("/");
  await page.locator("nav").getByText("设置", { exact: true }).click();
}
for (const width of [1160, 880])
  test("providers " + width, async ({ page }) => {
    await page.setViewportSize({ width, height: width === 880 ? 610 : 770 });
    const failures: string[] = [];
    page.on("pageerror", (err) => failures.push(err.message));
    await openSettings(page);
    const section = page.locator("#services"),
      modal = page.getByRole("dialog");
    await expect(section.locator("button")).toHaveCount(2);
    await expect(section).not.toContainText("DeepSeek");
    await section.getByText("添加内置供应商").click();
    await expect(modal.locator(".service-grid button")).toHaveCount(18);
    await page.screenshot({ path: "test-results/library-" + width + ".png" });
    await modal.getByPlaceholder("搜索名称或品牌").fill("深度求索");
    await modal.getByText("DeepSeek", { exact: true }).click();
    await modal
      .getByPlaceholder("粘贴密钥后自动获取模型")
      .fill("mock-credential");
    await expect(modal.getByText("3 个模型", { exact: true })).toBeVisible();
    await modal.getByRole("button", { name: "选择模型" }).click();
    await expect(modal.getByText("Embedding", { exact: true })).toHaveCount(0);
    await modal
      .getByRole("button", { name: "收藏 deepseek-v4-flash", exact: true })
      .click();
    await modal.getByText("收藏", { exact: true }).click();
    await expect(modal.locator(".pick-line")).toHaveCount(1);
    await modal.getByText("DeepSeek V4 Flash", { exact: true }).click();
    await page.screenshot({ path: "test-results/edit-" + width + ".png" });
    await modal.getByText("测试连接").click();
    await expect(modal.getByRole("status")).toContainText(
      "32 ms · 目录包含当前模型",
    );
    await expect(modal.getByRole("status")).toContainText("未执行推理");
    await modal.getByText("测试并保存").click();
    await expect(section).toContainText("deepseek-v4-flash");
    await section.getByText("添加自定义供应商").click();
    await modal.getByPlaceholder("例如 个人账号").fill("本机推理");
    await modal
      .getByPlaceholder("https://example.com/v1")
      .fill("http://127.0.0.1:11434/v1");
    await modal.getByPlaceholder("选择或手填模型 ID").fill("local-chat");
    await modal.getByText("直接保存").click();
    await expect(section.locator("article")).toHaveCount(2);
    await section.getByLabel("自动回退").check();
    await section.getByLabel("添加备用模型").selectOption({ index: 1 });
    await expect(section.locator(".route-panel")).toContainText(
      "本机推理 / local-chat",
    );
    await section.scrollIntoViewIfNeeded();
    await page.screenshot({ path: "test-results/services-" + width + ".png" });
    await section.getByRole("button", { name: "测试翻译" }).first().click();
    await expect(modal).toContainText("消耗 Token");
    await modal.getByText("确认测试").click();
    await expect(modal).toContainText("通过结构检查");
    await modal.getByLabel("关闭").click();
    await page.locator("nav").getByText("翻译工作台").click();
    await expect(
      page.getByLabel("当前供应商").locator("option:not([disabled])"),
    ).toHaveCount(2);
    await page.getByLabel("当前供应商").selectOption({ label: "本机推理" });
    await expect(page.locator(".service-strip")).toContainText("local-chat");
    await page.getByLabel("当前供应商").selectOption({ label: "DeepSeek" });
    await page.locator(".service-strip .model-switch").click();
    await modal.getByText("DeepSeek V4 Pro").click();
    await expect(page.locator(".service-strip")).toContainText(
      "deepseek-v4-pro",
    );
    await page.screenshot({ path: "test-results/picker-" + width + ".png" });
    await page.getByText("模型设置", { exact: true }).click();
    await section.getByLabel("删除 DeepSeek").click();
    await modal.getByText("确认删除").click();
    await expect(section.locator("article")).toHaveCount(1);
    await expect(section.getByText("当前使用")).toHaveCount(0);
    expect(
      await page
        .locator("main")
        .evaluate((el) => el.scrollWidth <= el.clientWidth),
    ).toBeTruthy();
    await page.locator("nav").getByText("翻译工作台").click();
    await expect(page.locator(".service-strip .model-switch")).toBeDisabled();
    await expect(page.getByLabel("当前供应商")).toHaveValue("");
    expect(failures).toEqual([]);
  });

test("unavailable catalog allows manual entry, editing endpoint resets key", async ({
  page,
}) => {
  await openSettings(page);
  const section = page.locator("#services"),
    modal = page.getByRole("dialog");
  await section.getByText("添加自定义供应商").click();
  await modal.getByPlaceholder("例如 个人账号").fill("私有服务");
  await modal
    .getByPlaceholder("https://example.com/v1")
    .fill("https://example.org/v1");
  await modal.getByPlaceholder("无认证的服务可留空").fill("first-fixture");
  await modal.getByText("获取模型列表").click();
  await expect(modal.getByRole("alert")).toContainText("404");
  await modal.getByPlaceholder("选择或手填模型 ID").fill("manual");
  await modal.getByText("直接保存").click();
  await expect(section).toContainText("manual");
  await section.getByText("编辑").click();
  await expect(modal.getByPlaceholder("已加密保存，留空保留")).toHaveValue("");
  await modal.getByPlaceholder("已加密保存，留空保留").fill("other-fixture");
  await modal
    .getByPlaceholder("https://example.com/v1")
    .fill("https://other.example.org/v1");
  await expect(modal.getByPlaceholder("无认证的服务可留空")).toHaveValue("");
  await expect(modal.getByRole("status")).toContainText("请重新填写密钥");
  await modal.getByText("取消").click();
});
test("multiple accounts remain locked until snapshot is applied", async ({
  page,
}) => {
  await openSettings(page);
  const section = page.locator("#services"),
    modal = page.getByRole("dialog");
  for (const name of ["DeepSeek", "DeepSeek 2"]) {
    await section.getByText("添加内置供应商").click();
    await modal.getByText("DeepSeek", { exact: true }).click();
    await expect(modal.getByPlaceholder("例如 个人账号")).toHaveValue(name);
    await modal.getByPlaceholder("粘贴密钥后自动获取模型").fill("test-fixture");
    await modal.getByPlaceholder("选择或手填模型 ID").fill("manual");
    await modal.getByText("直接保存").click();
    await expect(section.getByText(name, { exact: true })).toBeVisible();
  }
  await page.locator("nav").getByText("翻译工作台").click();
  await page.evaluate(() => {
    (window as any).holdNextSnapshot = true;
  });
  const chooser = page.getByLabel("当前供应商");
  await chooser.selectOption({ label: "DeepSeek 2" });
  await expect(chooser).toBeDisabled();
  await expect(page.locator(".service-strip .model-switch")).toBeDisabled();
  await page.waitForFunction(
    () => typeof (window as any).resumeSnapshot === "function",
  );
  await page.evaluate(() => (window as any).resumeSnapshot());
  await expect(chooser).toBeEnabled();
  await expect(chooser.locator("option:checked")).toHaveText("DeepSeek 2");
});
