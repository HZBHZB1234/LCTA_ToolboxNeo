import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import type {
  Page as EnhancementPage,
  Mod,
  Options,
  ApplyRequest,
  DomainId,
} from "../frontend/game-enhancement/bridge";

const catalog: Mod[] = JSON.parse(
  readFileSync("crates/game-enhancement/data/mods.json", "utf8"),
);
const domains: DomainId[] = [
  "X02-in",
  "X02-battle",
  "X02-settle",
  "X02-stage",
  "X02-rpg",
  "X02-other",
];
function snapshot(): EnhancementPage {
  const saved: Options = {
    display: {
      E01: false,
      E02: 100,
      E03: false,
      E04: null,
      E07: {
        hud: false,
        status: false,
        clash: false,
        total_damage: false,
        presentation_frame: false,
      },
      E08: false,
      M01: false,
    },
    mods: Object.fromEntries(
      catalog
        .filter((m) => m.kind !== "action")
        .map((m) => [
          m.id,
          m.kind === "number"
            ? { enabled: false, value: m.default }
            : m.default,
        ]),
    ) as Options["mods"],
    security: {
      X01: { mode: "off" },
      "X02-in": false,
      "X02-battle": false,
      "X02-settle": false,
      "X02-stage": false,
      "X02-rpg": false,
      "X02-other": false,
    },
  };
  return {
    environment: {
      gameDir: "E:/Games/Limbus Company",
      gameValid: true,
      gamePid: 1234,
      gameAssemblySha256: "a".repeat(64),
      loaders: [{ name: "示例加载器", exists: true, loaded: false }],
      nativeAvailable: true,
      nativeEmbedded: true,
      nativePath: null,
      errors: [],
    },
    saved,
    realEnabled: true,
    session: {
      phase: "connected",
      active: { generation: 7, options: structuredClone(saved) },
      error: null,
      restoreReceived: false,
      stopErrors: [],
      feedback: {
        targets: { selected: { ally: 1 }, allies: 2, enemies: 1 },
        security: { counts: [4, 3, 2, 1], window_ms: 123, jitter_ms: 6 },
        receipts: {
          M06: {
            error: "method_not_found",
            message: "缺少方法",
            hits: 2,
            value: 0,
          },
        },
      },
    },
    hotkey: {
      enabled: true,
      registered: false,
      combination: "Ctrl+Alt+Backspace",
      reason: "热键冲突",
      lastTriggeredAt: 123456789,
    },
    mods: catalog,
    security: {
      domains: domains.map((id, i) => ({
        id,
        title: "安全域 " + (i + 1),
        description: "域风险 " + (i + 1),
      })),
      rows: [
        {
          mod_id: "M07",
          mod_title: "我方生命保护",
          fields: ["示例字段"],
          sanitize: "示例项",
          status: "partial",
          evidence: "测试依据",
        },
      ],
    },
    enhancements: [
      { id: "E01", title: "精确胜率" },
      { id: "E02", title: "画面震动" },
      { id: "E03", title: "锁定技能镜头" },
      { id: "E04", title: "技能镜头缩放" },
      { id: "E07", title: "隐藏界面" },
      { id: "E08", title: "解除自动帧率限制" },
      { id: "M01", title: "自动跳过剧情" },
    ].map((item) => ({
      ...item,
      description: "显示说明",
    })) as EnhancementPage["enhancements"],
    hints: ["修改可能影响账号和存档。"],
    skillZoomOnPercent: 65,
    errors: [],
  };
}
async function open(page: Page, state = snapshot()) {
  await page.addInitScript((data) => {
    const calls: { command: string; params: any }[] = [];
    Object.assign(window, {
      calls,
      data,
      __TAURI_INTERNALS__: {
        invoke: async (command: string, params: any = {}) => {
          if (command === "execute" && params.action === "snapshot")
            return {
              config: { theme: "dark" },
              history: [],
              installed: [],
              network: [],
            };
          if (!command.startsWith("game_enhancement_")) return null;
          calls.push({ command, params: JSON.parse(JSON.stringify(params)) });
          const merge = (target: any, draft: any) => {
            for (const group of Object.keys(draft))
              Object.assign(
                target[group],
                structuredClone(JSON.parse(JSON.stringify(draft[group]))),
              );
          };
          switch (command) {
            case "game_enhancement_save":
              if (params.draft) merge(data.saved, params.draft);
              if (params.realEnabled != null)
                data.realEnabled = params.realEnabled;
              break;
            case "game_enhancement_apply": {
              const req: ApplyRequest = params.request;
              if ((window as any).rejectApply)
                throw {
                  code: "validation",
                  message: "输入无效",
                  fields: [
                    { field: "mods.M02.value", message: "倍率超出范围" },
                  ],
                  status: 42,
                };
              if ((window as any).stallApply) return new Promise(() => {});
              const active = data.session.active!;
              active.generation = req.generation;
              merge(active.options, req.draft);
              for (const action of req.actions)
                data.session.feedback.receipts[action.id] = {
                  error: null,
                  hits: 1,
                  message: "已执行动作",
                  value: 100,
                };
              break;
            }
            case "game_enhancement_pause":
              data.session.phase = params.paused ? "paused" : "connected";
              break;
            case "game_enhancement_stop":
              data.realEnabled = false;
              data.session.phase = "stopped";
              data.session.active = null;
              data.session.restoreReceived = true;
              data.session.stopErrors = [
                {
                  code: "stop_timeout",
                  message: "等待还原超时",
                  status: null,
                  fields: [],
                },
              ];
              break;
            case "game_enhancement_hotkey":
              data.hotkey.enabled = params.enabled;
              break;
            case "game_enhancement_clear_safety":
              data.saved.security.X01 = { mode: "off" };
              break;
            case "game_enhancement_state":
            case "game_enhancement_preflight":
              break;
            default:
              throw Error("Unexpected command: " + command);
          }
          return structuredClone(data);
        },
      },
    });
  }, state);
  await page.goto("/");
  await page.locator("nav").getByText("游戏增强").click();
  await expect(
    page.getByRole("switch", { name: "允许连接游戏" }),
  ).toBeVisible();
}
function calls(page: Page, name: string) {
  return page.evaluate(
    (name) =>
      (window as any).calls
        .filter((c: any) => c.command === "game_enhancement_" + name)
        .map((c: any) => c.params),
    name,
  );
}
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true });
const row = (page: Page, id: string) => page.locator(`[data-feature="${id}"]`);
const shortcut = "Control+Alt+Backspace";
test("三区、目录与回执，逐项说明风险，取消后不提交", async ({ page }) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await open(page);
  for (const title of ["游戏增强", "增强", "修改", "安全"])
    await expect(
      page.getByRole("heading", { name: new RegExp("^" + title) }),
    ).toBeVisible();
  await expect(page.locator("main")).toContainText(
    "示例加载器 · 存在 / 未加载",
  );
  await expect(page.locator("main")).toContainText("热键冲突");
  await expect(page.locator("main")).toContainText("4 / 3 / 2 / 1");
  await expect(page.locator("main .card")).toHaveCount(0);
  await expect(page.locator("#ge-mods [data-feature]")).toHaveCount(36);
  await expect(page.getByRole("switch", { name: /安全域/ })).toHaveCount(6);
  await expect(row(page, "M06")).toContainText(
    "未找到方法（method_not_found）",
  );
  await expect(row(page, "M06")).toContainText("返回值 0");
  await expect(row(page, "M06").locator('option[value="2"]')).toBeDisabled();
  expect(
    await page.locator("main").evaluate((e) => e.scrollWidth <= e.clientWidth),
  ).toBeTruthy();
  await row(page, "M07").getByRole("switch").check();
  await expect(page.locator("tbody")).toContainText("草稿已启用");
  await row(page, "X02-battle").getByRole("switch").check();
  await button(page, "应用").click();
  const modal = page.getByRole("dialog");
  await expect(modal).toContainText("影响我方生命结算");
  await expect(modal).toContainText("域风险 2");
  await button(page, "取消").click();
  await expect(modal).toBeHidden();
  expect(await calls(page, "apply")).toEqual([]);
  await button(page, "应用").click();
  await button(page, "确认应用").click();
  await expect
    .poll(() => calls(page, "apply"))
    .toEqual([
      {
        request: {
          generation: 8,
          confirmed: true,
          actions: [],
          draft: { mods: { M07: true }, security: { "X02-battle": true } },
        },
      },
    ]);
  await expect(button(page, "应用")).toBeDisabled();
  await expect(button(page, "保存")).toBeEnabled();
  await button(page, "紧急关闭").click();
  expect(await calls(page, "stop")).toHaveLength(1);
  await expect(page.locator("main")).toContainText("已收到还原回执");
  await expect(page.locator("main")).toContainText("停止错误 · 停止超时");
});

test("轮询保留草稿，保存与应用分离，镜头互斥和显式 null", async ({ page }) => {
  await open(page);
  const zoom = row(page, "E04").getByRole("switch");
  await zoom.check();
  await expect(page.getByLabel("缩放比例")).toHaveValue("65");
  await page.getByLabel("缩放比例").fill("0");
  const count = (await calls(page, "state")).length;
  await expect
    .poll(async () => (await calls(page, "state")).length)
    .toBeGreaterThan(count);
  await button(page, "保存").click();
  expect(await calls(page, "save")).toEqual([
    { draft: { display: { E04: 0 } } },
  ]);
  expect(await calls(page, "apply")).toEqual([]);
  await button(page, "应用").click();
  await row(page, "E03").getByRole("switch").check();
  await expect(zoom).not.toBeChecked();
  await button(page, "应用").click();
  expect(await calls(page, "apply")).toEqual([
    {
      request: {
        generation: 8,
        confirmed: false,
        actions: [],
        draft: { display: { E04: 0 } },
      },
    },
    {
      request: {
        generation: 9,
        confirmed: false,
        actions: [],
        draft: { display: { E03: true, E04: null } },
      },
    },
  ]);
  await button(page, "重置草稿").click();
  await expect(page.getByLabel("缩放比例")).toHaveValue("0");
  await expect(button(page, "应用")).toBeEnabled();
});

test("动作只提交所选参数，支持单体、全体与敌方目标", async ({ page }) => {
  await open(page);
  await row(page, "M07").getByRole("switch").check();
  const run = async (id: string) => {
    await row(page, id).getByRole("button", { name: "执行" }).click();
    await button(page, "确认应用").click();
    await expect(row(page, id)).toContainText("已执行动作");
  };
  await expect(row(page, "A18").getByRole("combobox")).toHaveValue(
    "我方第 2 位",
  );
  await row(page, "A18")
    .getByRole("combobox")
    .selectOption({ label: "我方第 1 位" });
  await run("A18");
  await row(page, "A17")
    .getByRole("combobox")
    .selectOption({ label: "全体我方" });
  await run("A17");
  await row(page, "A25")
    .getByRole("combobox")
    .selectOption({ label: "敌方第 1 位" });
  await run("A25");
  await expect(row(page, "A24").getByRole("button")).toBeDisabled();
  await row(page, "A24").getByRole("textbox").fill("示例");
  await run("A24");
  expect(await calls(page, "apply")).toEqual(
    [
      { id: "A18", target: { ally: 0 }, value: 100 },
      { id: "A17", target: "team" },
      { id: "A25", target: { enemy: 0 }, name: "" },
      {
        id: "A24",
        target: { ally: 1 },
        name: "示例",
        stacks: 1,
        turns: 1,
        rounds: 0,
      },
    ].map((action, i) => ({
      request: {
        generation: 8 + i,
        confirmed: true,
        draft: {},
        actions: [action],
      },
    })),
  );
});

test("面板快捷键仅在页面激活且没有弹窗和输入焦点时响应", async ({ page }) => {
  await open(page);
  const search = page.getByRole("searchbox");
  await search.fill("M07");
  await page.keyboard.press(shortcut);
  await search.fill("M07");
  await expect(row(page, "M02")).toBeHidden();
  await row(page, "M07").getByRole("switch").check();
  await button(page, "应用").click();
  await page.keyboard.press(shortcut);
  await button(page, "取消").click();
  await expect(page.getByRole("dialog")).toBeHidden();
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.keyboard.press(shortcut);
  expect(await calls(page, "stop")).toEqual([]);
  await page.locator("nav").getByText("游戏增强").click();
  await page.keyboard.press(shortcut);
  await expect(page.getByText(/响应 1 \/ 忽略 2/)).toBeVisible();
  expect(await calls(page, "stop")).toHaveLength(1);
});

test("许可预检、标题刷新、热键以及空安全数据", async ({ page }) => {
  const data = snapshot();
  data.realEnabled = false;
  data.session.phase = "waitingConsent";
  data.session.active = null;
  data.security = { domains: [], rows: [] };
  await open(page, data);
  await expect(button(page, "应用")).toBeDisabled();
  await expect(page.getByText("暂无安全域数据。")).toBeVisible();
  await expect(page.getByText("暂无覆盖矩阵数据。")).toBeVisible();
  await page.getByTitle("刷新", { exact: true }).click();
  await page.getByRole("switch", { name: "允许连接游戏" }).check();
  await page.getByRole("switch", { name: "允许连接游戏" }).uncheck();
  await page.getByRole("switch", { name: "全局急停热键" }).uncheck();
  expect(await calls(page, "preflight")).toHaveLength(2);
  expect(await calls(page, "save")).toEqual([
    { realEnabled: true, gameDir: data.environment.gameDir },
    { realEnabled: false },
  ]);
  expect(await calls(page, "hotkey")).toEqual([{ enabled: false }]);
});

test("目标缺失、暂停恢复、手动安全参数与清除确认", async ({ page }) => {
  const data = snapshot();
  data.session.feedback.targets = { selected: null, allies: 0, enemies: 0 };
  await open(page, data);
  await expect(row(page, "A18")).toContainText("暂无可选目标");
  await expect(row(page, "A18").getByRole("button")).toBeDisabled();
  await button(page, "暂停会话").click();
  await expect(button(page, "应用")).toBeDisabled();
  await button(page, "恢复会话").click();
  expect(await calls(page, "pause")).toEqual([
    { paused: true },
    { paused: false },
  ]);
  await page.getByLabel("计数模式").selectOption("manual");
  await page.getByLabel("计数 1").fill("7");
  await page.getByLabel("窗口（毫秒）").fill("500");
  await button(page, "应用").click();
  await expect(page.getByRole("dialog")).toContainText("窗口 500");
  await button(page, "确认应用").click();
  expect((await calls(page, "apply"))[0].request.draft.security.X01).toEqual({
    mode: "manual",
    counts: [7, 0, 0, 0],
    window_ms: 500,
    jitter_ms: 0,
  });
  await button(page, "清除安全设置").click();
  await button(page, "取消").click();
  expect(await calls(page, "clear_safety")).toEqual([]);
  await button(page, "清除安全设置").click();
  await button(page, "确认清除").click();
  await expect(page.getByLabel("计数模式")).toHaveValue("off");
  expect(await calls(page, "clear_safety")).toHaveLength(1);
});

test("保留字段错误，应用阻塞时允许急停", async ({ page }) => {
  await open(page);
  await row(page, "M02").getByRole("switch").check();
  await row(page, "M02").getByRole("combobox").selectOption("200");
  await page.evaluate(() => {
    (window as any).rejectApply = true;
  });
  await button(page, "应用").click();
  await button(page, "确认应用").click();
  await expect(row(page, "M02")).toContainText("倍率超出范围");
  await expect(page.getByRole("alert")).toContainText("状态码 42");
  await page.evaluate(() => {
    Object.assign(window, { rejectApply: false, stallApply: true });
  });
  await button(page, "应用").click();
  await button(page, "确认应用").click();
  await expect(button(page, "应用")).toBeDisabled();
  await button(page, "紧急关闭").click();
  expect(await calls(page, "stop")).toHaveLength(1);
});

test("会话版本变化撤销旧确认，保留草稿并按新版本应用", async ({ page }) => {
  await open(page);
  await row(page, "M07").getByRole("switch").check();
  await button(page, "应用").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.evaluate(() => {
    (window as any).data.session.active.generation = 12;
  });
  await expect(page.getByRole("dialog")).toBeHidden();
  expect(await calls(page, "apply")).toEqual([]);
  await expect(row(page, "M07").getByRole("switch")).toBeChecked();
  await button(page, "应用").click();
  await button(page, "确认应用").click();
  expect((await calls(page, "apply"))[0].request.generation).toBe(13);
});

test("预检若发现目录变更则不授权，显示原因并允许重新核对", async ({ page }) => {
  const data = snapshot();
  data.realEnabled = false;
  data.session.phase = "waitingConsent";
  data.session.active = null;
  await open(page, data);
  const grant = page.getByRole("switch", { name: "允许连接游戏" });
  await page.evaluate(() => {
    (window as any).data.environment.gameDir = "E:/New Game";
  });
  await grant.click();
  await expect(page.getByRole("alert")).toContainText("游戏目录已变更");
  await expect(grant).not.toBeChecked();
  expect(await calls(page, "save")).toEqual([]);
  await grant.check();
  expect(await calls(page, "save")).toEqual([
    { realEnabled: true, gameDir: "E:/New Game" },
  ]);
});
