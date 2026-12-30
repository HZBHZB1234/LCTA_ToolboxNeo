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
              version: "0.6.0",
              config: { theme: "dark" },
              history: [],
              installed: [],
              network: [],
            };
          if (command === "execute" && params.action === "save")
            return { config: { theme: "dark", ...params.config } };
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
const tab = (page: Page, name: string) =>
  page.getByRole("tab", { name }).click();
const category = (page: Page, name: string) =>
  page
    .getByRole("group", { name: "修改分类" })
    .getByRole("button", { name })
    .click();
async function battle(page: Page) {
  await tab(page, "游戏修改");
  await category(page, "战斗");
}
test("分页隐藏内部信息，跨页确认保留风险说明，取消后不提交", async ({
  page,
}) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await open(page);
  await expect(page.locator("nav button")).toHaveText([
    "首页",
    "汉化管理",
    "翻译工作台",
    "文本增强",
    "启动器",
    "镜之种",
    "游戏增强",
    "任务中心",
    "设置",
  ]);
  await expect(page.getByRole("heading", { name: "游戏增强" })).toBeVisible();
  await expect(page.getByRole("tab")).toHaveCount(3);
  await expect(page.getByRole("tabpanel")).toHaveCount(1);
  await expect(page.locator("#ge-mods")).toBeHidden();
  await expect(page.locator("main")).toContainText("全局快捷键已被占用");
  await expect(page.locator("main")).not.toContainText(
    /示例加载器|PID|SHA-256|原生库|4 \/ 3 \/ 2 \/ 1|回执|返回值|method_not_found|M06|X02|覆盖矩阵|测试依据|域风险|响应次数|会话/,
  );
  await battle(page);
  await expect(page.locator("#ge-mods [data-feature]")).toHaveCount(36);
  await expect(row(page, "M06")).toContainText("当前游戏版本暂不支持此功能");
  await expect(row(page, "M06").locator('option[value="2"]')).toBeDisabled();
  expect(
    await page.locator("main").evaluate((e) => e.scrollWidth <= e.clientWidth),
  ).toBeTruthy();
  await row(page, "M07").getByRole("switch").check();
  await expect(row(page, "M07")).toContainText("未保存");
  await tab(page, "安全设置");
  await expect(page.locator("#ge-security").getByRole("switch")).toHaveCount(6);
  await row(page, "X02-battle").getByRole("switch").check();
  await button(page, "应用到游戏").click();
  const modal = page.getByRole("dialog");
  await expect(modal).toContainText("影响我方生命结算");
  await expect(modal).toContainText("战斗记录");
  await expect(modal).toContainText("可能影响账号和存档");
  await expect(modal).not.toContainText(/M07|X02|域风险/);
  await button(page, "取消").click();
  await expect(modal).toBeHidden();
  expect(await calls(page, "apply")).toEqual([]);
  await button(page, "应用到游戏").click();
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
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await expect(button(page, "保存")).toBeEnabled();
  await button(page, "紧急关闭").click();
  expect(await calls(page, "stop")).toHaveLength(1);
  await expect(page.getByRole("alert")).toContainText("还原超时");
  await expect(page.locator("main")).not.toContainText(/stop_timeout|回执/);
});

test("轮询保留草稿，保存与应用分离，镜头互斥和显式 null", async ({ page }) => {
  await open(page);
  const zoom = page.getByRole("radio", { name: "自定义缩放" });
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
  await button(page, "应用到游戏").click();
  await page.getByRole("radio", { name: "锁定" }).check();
  await expect(zoom).not.toBeChecked();
  await button(page, "应用到游戏").click();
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
  await button(page, "撤销更改").click();
  await expect(page.getByLabel("缩放比例")).toHaveValue("0");
  await expect(button(page, "应用到游戏")).toBeEnabled();
});

test("动作只提交所选参数，支持单体、全体与敌方目标", async ({ page }) => {
  await open(page);
  await battle(page);
  await row(page, "M07").getByRole("switch").check();
  await category(page, "单位操作");
  const run = async (id: string) => {
    await row(page, id).getByRole("button", { name: "执行" }).click();
    await button(page, "确认执行").click();
    await expect(page.locator(".ge-dock")).toContainText("已执行");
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
  await tab(page, "游戏修改");
  const search = page.getByRole("searchbox");
  await search.fill("M07");
  await page.keyboard.press(shortcut);
  await search.fill("M07");
  await expect(row(page, "M02")).toBeHidden();
  await row(page, "M07").getByRole("switch").check();
  await button(page, "应用到游戏").click();
  await page.keyboard.press(shortcut);
  await button(page, "取消").click();
  await expect(page.getByRole("dialog")).toBeHidden();
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.keyboard.press(shortcut);
  expect(await calls(page, "stop")).toEqual([]);
  await page.locator("nav").getByText("游戏增强").click();
  await page.keyboard.press(shortcut);
  await expect(page.locator("main")).toContainText("增强已关闭");
  await expect(page.locator("main")).not.toContainText(/响应 1|忽略 2/);
  expect(await calls(page, "stop")).toHaveLength(1);
});

test("等待 PortableLethe 期间可以取消连接，页面不显示事件细节", async ({
  page,
}) => {
  const data = snapshot();
  data.session.phase = "waitingForLoader";
  data.session.active = null;
  await open(page, data);
  const panel = page.getByRole("region", { name: "游戏连接" });
  await expect(panel).toContainText("等待 PortableLethe 启动");
  await expect(panel).toContainText("更新 PortableLethe 后重启游戏");
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await page.evaluate(() => {
    (window as any).data.session.phase = "waitingForMode";
  });
  await page.getByTitle("刷新", { exact: true }).click();
  await expect(panel).toContainText("等待 PortableLethe 就绪");
  await expect(panel).toContainText("选择启动模式");
  await expect(panel).not.toContainText(/event-v1|IL2CPP|PortableLethe\.Ready/);
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await page.getByRole("switch", { name: "允许连接游戏" }).uncheck();
  expect(await calls(page, "save")).toEqual([{ realEnabled: false }]);
  expect(await calls(page, "apply")).toEqual([]);
});

test("许可预检、标题刷新、热键以及空安全数据", async ({ page }) => {
  const data = snapshot();
  data.realEnabled = false;
  data.session.phase = "waitingConsent";
  data.session.active = null;
  data.security = { domains: [], rows: [] };
  await open(page, data);
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await tab(page, "安全设置");
  await expect(page.getByText("暂无可用的记录设置")).toBeVisible();
  await page.getByTitle("刷新", { exact: true }).click();
  await page.getByRole("switch", { name: "允许连接游戏" }).check();
  await page.getByRole("switch", { name: "允许连接游戏" }).uncheck();
  await button(page, "连接设置与快捷键").click();
  await page.getByRole("switch", { name: "全局快捷键" }).uncheck();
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
  await tab(page, "游戏修改");
  await category(page, "单位操作");
  await expect(row(page, "A18")).toContainText("暂无可选目标");
  await expect(row(page, "A18").getByRole("button")).toBeDisabled();
  await button(page, "暂停").click();
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await button(page, "恢复").click();
  expect(await calls(page, "pause")).toEqual([
    { paused: true },
    { paused: false },
  ]);
  await tab(page, "安全设置");
  await page.getByLabel("计数模式").selectOption("manual");
  await page.getByLabel("计数 1").fill("7");
  await page.getByLabel("窗口（毫秒）").fill("500");
  await button(page, "应用到游戏").click();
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
  await tab(page, "游戏修改");
  await row(page, "M02").getByRole("switch").check();
  await button(page, "2×").click();
  await page.evaluate(() => {
    (window as any).rejectApply = true;
  });
  await button(page, "应用到游戏").click();
  await button(page, "确认应用").click();
  await expect(row(page, "M02")).toContainText("倍率超出范围");
  await expect(page.getByRole("alert")).toContainText("请检查");
  await expect(page.locator("main")).not.toContainText(
    /状态码 42|mods\.M02|validation/,
  );
  await page.evaluate(() => {
    Object.assign(window, { rejectApply: false, stallApply: true });
  });
  await button(page, "应用到游戏").click();
  await button(page, "确认应用").click();
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await button(page, "紧急关闭").click();
  expect(await calls(page, "stop")).toHaveLength(1);
});

test("会话版本变化撤销旧确认，保留草稿并按新版本应用", async ({ page }) => {
  await open(page);
  await battle(page);
  await row(page, "M07").getByRole("switch").check();
  await button(page, "应用到游戏").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.evaluate(() => {
    (window as any).data.session.active.generation = 12;
  });
  await expect(page.getByRole("dialog")).toBeHidden();
  expect(await calls(page, "apply")).toEqual([]);
  await expect(row(page, "M07").getByRole("switch")).toBeChecked();
  await button(page, "应用到游戏").click();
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
  await expect(page.getByText("E:/New Game")).toBeVisible();
  await expect(grant).not.toBeChecked();
  expect(await calls(page, "save")).toEqual([]);
  await grant.check();
  expect(await calls(page, "save")).toEqual([
    { realEnabled: true, gameDir: "E:/New Game" },
  ]);
});

test("未连接时可保存画面偏好，滑杆和数值同步，隐藏选项可一键还原", async ({
  page,
}) => {
  const data = snapshot();
  data.session.phase = "notRunning";
  data.realEnabled = false;
  data.session.active = null;
  data.environment.gamePid = null;
  await open(page, data);
  const magnitude = page.getByRole("spinbutton", { name: "画面震动" });
  const slider = page.getByRole("slider", { name: "画面震动强度" });
  await magnitude.fill("40");
  await expect(slider).toHaveValue("40");
  await slider.press("ArrowLeft");
  await expect(magnitude).toHaveValue("39");
  const hud = page.getByRole("checkbox", { name: "战斗界面" });
  const clash = page.getByRole("checkbox", { name: "拼点" });
  await hud.check();
  await clash.check();
  await button(page, "全部显示").click();
  await expect(hud).not.toBeChecked();
  await expect(clash).not.toBeChecked();
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await button(page, "保存").click();
  expect(await calls(page, "save")).toEqual([
    { draft: { display: { E02: 39 } } },
  ]);
  expect(await calls(page, "apply")).toEqual([]);
});

test("切换分类保留输入，校验提示能定位筛选之外的无效设置", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await open(page);
  const display = page.getByRole("tab", { name: "画面与体验" });
  await display.press("ArrowRight");
  await expect(page.getByRole("tab", { name: "游戏修改" })).toBeFocused();
  await category(page, "单位操作");
  await row(page, "A24").getByRole("textbox").fill("保留内容");
  const search = page.getByRole("searchbox");
  await search.fill("找不到的功能");
  await expect(page.getByText("没有匹配的修改项")).toBeVisible();
  await button(page, "清除筛选").click();
  await category(page, "战斗");
  const input = row(page, "M04").getByRole("spinbutton");
  await input.fill("");
  await expect(button(page, "保存")).toBeDisabled();
  await expect(button(page, "应用到游戏")).toBeDisabled();
  await search.fill("添加状态");
  await expect(row(page, "A24").getByRole("textbox")).toHaveValue("保留内容");
  await display.click();
  await button(page, "请检查己方伤害倍率").click();
  await expect(search).toHaveValue("");
  await expect(input).toBeFocused();
  await input.fill("150");
  await expect(button(page, "保存")).toBeEnabled();
  await tab(page, "画面与体验");
  const shake = page.getByRole("spinbutton", { name: "画面震动" });
  await shake.fill("");
  await expect(button(page, "请检查画面震动")).toBeVisible();
  await button(page, "撤销更改").click();
  await expect(shake).toHaveValue("100");
  expect(errors).toEqual([]);
});

test("未找到游戏时可直接前往设置，未知错误和路径不进入提示", async ({
  page,
}) => {
  const data = snapshot();
  data.session.active = null;
  data.session.phase = "notRunning";
  data.realEnabled = false;
  data.environment.gameValid = false;
  data.environment.gameDir = "";
  data.environment.errors = [
    {
      code: "internal_error",
      message: "C:/internal/private.dll",
      status: 999,
      fields: [{ field: "display.E01", message: "impl::private_method()" }],
    },
  ];
  await open(page, data);
  await expect(
    page.getByRole("switch", { name: "允许连接游戏" }),
  ).toBeDisabled();
  await expect(page.getByRole("alert")).toContainText("请刷新后重试");
  await expect(page.locator("main")).not.toContainText(
    /private|internal|\.dll|999/,
  );
  await button(page, "前往设置").click();
  await expect(
    page.getByRole("heading", { name: "设置", exact: true }),
  ).toBeVisible();
  await button(page, "资源与其他工具").click();
  await expect(
    page.getByRole("heading", { name: "工具", exact: true }),
  ).toBeVisible();
  await page.locator("nav").getByText("任务中心").click();
  await expect(page.getByRole("heading", { name: "任务中心" })).toBeVisible();
});

for (const [width, height, theme] of [
  [1160, 770, "dark"],
  [880, 610, "light"],
] as const) {
  test(`游戏增强布局 ${width} · ${theme}`, async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.setViewportSize({ width, height });
    const data = snapshot();
    data.realEnabled = false;
    data.session.phase = "notRunning";
    data.session.active = null;
    data.session.feedback.receipts = {};
    data.hotkey.enabled = false;
    data.environment.gamePid = null;
    data.security = JSON.parse(
      readFileSync("crates/game-enhancement/data/security.json", "utf8"),
    );
    await open(page, data);
    if (theme === "light") await page.getByTitle("切换主题").click();
    await expect(page.locator("html")).toHaveAttribute("data-mode", theme);
    for (const [id, name] of [
      ["display", "画面与体验"],
      ["mods", "游戏修改"],
      ["security", "安全设置"],
    ]) {
      await tab(page, name);
      await expect(page.locator("#ge-" + id)).toBeVisible();
      await expect(page.locator(".status.error")).toHaveCount(0);
      const fits = await page.locator(".ge-page").evaluate((el) => {
        const content = el.querySelector(".ge-panels")!.getBoundingClientRect();
        const controls = el.querySelector(".ge-dock")!.getBoundingClientRect();
        return (
          content.bottom <= controls.top + 1 &&
          controls.bottom <= window.innerHeight + 1
        );
      });
      expect(fits, name + " 的默认内容应完整显示在操作栏上方").toBeTruthy();
      expect(
        await page
          .locator("main")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      ).toBeTruthy();
      await expect(page.locator("main")).not.toContainText(
        /ReqPacket|\.ctor|SHA-256|MirrorDungeonInputAnalytics|SendAsync|X02-|返回值|加载器|草稿|会话|回执|命中/,
      );
      await page.screenshot({ path: `test-results/ge-${id}-${width}.png` });
    }
    await tab(page, "游戏修改");
    const groups = page
      .getByRole("group", { name: "修改分类" })
      .getByRole("button");
    let count = 0;
    for (const group of await groups.all()) {
      await group.click();
      count += await page.locator("#ge-mods [data-feature]:visible").count();
      expect(
        await page
          .locator("main")
          .evaluate((el) => el.scrollWidth <= el.clientWidth),
      ).toBeTruthy();
    }
    expect(count).toBe(catalog.length);
    expect(errors).toEqual([]);
  });
}
