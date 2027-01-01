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
    revocation: 0,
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
  await page.addInitScript(
    ({ data, defaults }) => {
      const calls: { command: string; params: any }[] = [];
      let closeWindow: () => Promise<void>;
      Object.assign(window, {
        calls,
        data,
        __TAURI_INTERNALS__: {
          metadata: { currentWindow: { label: "main" } },
          transformCallback: (callback: unknown) => callback,
          invoke: async (command: string, params: any = {}) => {
            if (
              command === "plugin:event|listen" &&
              params.event === "tauri://close-requested"
            ) {
              closeWindow = () => params.handler({ event: params.event });
              return 1;
            }
            if (command === "plugin:window|close") return closeWindow();
            if (command === "plugin:window|destroy") {
              (window as any).atClose = structuredClone(data);
              return;
            }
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
                if (params.draft) {
                  if ((window as any).rejectSave)
                    throw { code: "storage", fields: [], message: "test" };
                  if (
                    params.revocation !== data.revocation ||
                    params.gameDir !== data.environment.gameDir
                  )
                    throw {
                      code: "edits_cancelled",
                      fields: [],
                      message: "test",
                    };
                  merge(data.saved, params.draft);
                }
                if (params.realEnabled === false) data.revocation++;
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
                if ((window as any).stallApply) {
                  await new Promise<void>((resolve) => {
                    (window as any).releaseApply = resolve;
                  });
                  if (!data.session.active) return structuredClone(data);
                }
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
                data.revocation++;
                data.saved.mods = structuredClone(defaults.mods);
                data.saved.security = structuredClone(defaults.security);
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
                data.saved.security = structuredClone(defaults.security);
                if (data.session.active) {
                  data.session.active.options.security = structuredClone(
                    defaults.security,
                  );
                  data.session.active.generation++;
                }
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
    },
    { data: state, defaults: snapshot().saved },
  );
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
test("切换修改和安全开关自动生效，保留风险说明并隐藏内部信息", async ({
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
    /示例加载器|PID|SHA-256|原生库|4 \/ 3 \/ 2 \/ 1|回执|返回值|M06|X02|覆盖矩阵|测试依据|域风险|响应次数|会话/,
  );
  await battle(page);
  await expect(page.locator("#ge-mods [data-feature]")).toHaveCount(36);
  await expect(row(page, "M06")).toContainText(
    "当前游戏版本暂不支持此功能。（method_not_found）",
  );
  await expect(row(page, "M06").locator('option[value="2"]')).toBeDisabled();
  expect(
    await page.locator("main").evaluate((e) => e.scrollWidth <= e.clientWidth),
  ).toBeTruthy();
  await row(page, "M07").getByRole("switch").check();
  await expect(row(page, "M07")).toContainText("影响我方生命结算");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await tab(page, "安全设置");
  await expect(page.locator("#ge-security").getByRole("switch")).toHaveCount(6);
  await expect(page.locator("#ge-security")).toContainText(
    "可能影响账号和存档",
  );
  await row(page, "X02-battle").getByRole("switch").check();
  await expect
    .poll(() => calls(page, "apply"))
    .toEqual([
      {
        request: {
          generation: 8,
          confirmed: true,
          actions: [],
          draft: { mods: { M07: true } },
        },
      },
      {
        request: {
          generation: 9,
          confirmed: true,
          actions: [],
          draft: { security: { "X02-battle": true } },
        },
      },
    ]);
  expect((await calls(page, "save")).map((p) => p.draft)).toEqual([
    { mods: { M07: true } },
    { security: { "X02-battle": true } },
  ]);
  await expect(page.locator("main")).not.toContainText(
    /未保存|待应用|撤销更改|应用到游戏|确认应用/,
  );
  await expect(button(page, "保存")).toHaveCount(0);
  await button(page, "紧急关闭").click();
  expect(await calls(page, "stop")).toHaveLength(1);
  await expect(page.getByRole("alert")).toContainText("还原超时");
  await expect(page.locator("main")).not.toContainText(/stop_timeout|回执/);
});

test("镜头互斥，零值和显式 null 均即时生效，刷新不重复应用", async ({
  page,
}) => {
  const data = snapshot();
  data.saved.mods.M07 = true;
  data.saved.security["X02-battle"] = true;
  await open(page, data);
  const zoom = page.getByRole("radio", { name: "自定义缩放" });
  await zoom.check();
  await expect(page.getByLabel("缩放比例")).toHaveValue("65");
  await page.getByLabel("缩放比例").fill("0");
  await expect.poll(() => calls(page, "apply")).toHaveLength(2);
  await page.getByRole("radio", { name: "锁定" }).check();
  await expect(zoom).not.toBeChecked();
  await button(page, "刷新状态").click();
  const patches = [
    { display: { E04: 65 } },
    { display: { E04: 0 } },
    { display: { E03: true, E04: null } },
  ];
  expect(await calls(page, "apply")).toEqual(
    patches.map((draft, i) => ({
      request: { generation: 8 + i, confirmed: false, actions: [], draft },
    })),
  );
  expect((await calls(page, "save")).map((p) => p.draft)).toEqual(patches);
  await battle(page);
  await expect(row(page, "M07").getByRole("switch")).not.toBeChecked();
});

test("动作只提交所选参数，支持单体、全体与敌方目标", async ({ page }) => {
  await open(page);
  await battle(page);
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
  await search.fill("M08");
  await row(page, "M08").getByRole("button", { name: "执行" }).click();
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

test("连接失败时显示错误码和状态码且不泄露原始消息", async ({ page }) => {
  const data = snapshot();
  data.session.phase = "failed";
  data.session.active = null;
  data.session.error = {
    code: "runtime_unavailable",
    message: "C:\\secret\\native.dll pid 1234",
    fields: [],
    status: 6,
  };
  await open(page, data);
  const panel = page.getByRole("region", { name: "游戏连接" });
  await expect(panel).toContainText("连接失败");
  await expect(panel).toContainText("错误码");
  await expect(panel).toContainText("runtime_unavailable");
  await expect(panel).toContainText("状态码");
  await expect(panel).toContainText("6");
  await expect(panel).not.toContainText(/secret|native\.dll|pid 1234/);
  await page.evaluate(() => {
    (window as any).data.session.error = {
      code: "pipe_closed",
      message: "internal detail",
      fields: [],
      status: null,
    };
  });
  await page.getByTitle("刷新", { exact: true }).click();
  await expect(panel).toContainText("pipe_closed");
  await expect(panel).not.toContainText("状态码");
  await expect(panel).not.toContainText("internal detail");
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
  await expect(button(page, "应用到游戏")).toHaveCount(0);
  await page.evaluate(() => {
    (window as any).data.session.phase = "waitingForMode";
  });
  await page.getByTitle("刷新", { exact: true }).click();
  await expect(panel).toContainText("等待 PortableLethe 就绪");
  await expect(panel).toContainText("选择启动模式");
  await expect(panel).not.toContainText(/event-v1|IL2CPP|PortableLethe\.Ready/);
  await expect(button(page, "应用到游戏")).toHaveCount(0);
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
  await expect(button(page, "应用到游戏")).toHaveCount(0);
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
  await tab(page, "画面与体验");
  await page.getByRole("switch", { name: "精确胜率" }).check();
  await expect.poll(() => calls(page, "save")).toHaveLength(1);
  expect(await calls(page, "apply")).toHaveLength(0);
  await button(page, "恢复").click();
  await expect.poll(() => calls(page, "apply")).toHaveLength(1);
  expect((await calls(page, "apply"))[0].request.draft).toEqual({
    display: { E01: true },
  });
  expect(await calls(page, "pause")).toEqual([
    { paused: true },
    { paused: false },
  ]);
  await tab(page, "安全设置");
  await page.getByLabel("计数模式").selectOption("manual");
  await page.getByLabel("计数 1").fill("7");
  await page.getByLabel("窗口（毫秒）").fill("500");
  await expect
    .poll(
      async () =>
        (await calls(page, "apply")).at(-1)?.request.draft.security?.X01,
    )
    .toEqual({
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

test("保留字段错误，重试阻塞时允许急停，旧回执不再触发同步", async ({
  page,
}) => {
  await open(page);
  await tab(page, "游戏修改");
  await page.evaluate(() => {
    (window as any).rejectApply = true;
  });
  await row(page, "M02").getByRole("switch").check();
  await expect(row(page, "M02")).toContainText("倍率超出范围");
  await expect(page.getByRole("alert")).toContainText("请检查");
  await expect(page.locator("main")).not.toContainText(
    /状态码 42|mods\.M02|validation/,
  );
  await button(page, "刷新状态").click();
  expect(await calls(page, "apply")).toHaveLength(1);
  await page.evaluate(() => {
    Object.assign(window, { rejectApply: false, stallApply: true });
  });
  await button(page, "重试").click();
  await expect.poll(() => calls(page, "apply")).toHaveLength(2);
  await button(page, "2×").click();
  await button(page, "紧急关闭").click();
  await page.evaluate(() => (window as any).releaseApply());
  await expect(row(page, "M02").getByRole("switch")).not.toBeChecked();
  await button(page, "刷新状态").click();
  expect(await calls(page, "stop")).toHaveLength(1);
  expect(await calls(page, "save")).toHaveLength(1);
  expect(await calls(page, "apply")).toHaveLength(2);
});

test("应用失败后新的修改仍会保存并重试应用", async ({ page }) => {
  await open(page);
  await battle(page);
  await page.evaluate(() => {
    (window as any).rejectApply = true;
  });
  await row(page, "M04").getByRole("switch").check();
  await expect.poll(() => calls(page, "apply")).toHaveLength(1);
  await expect.poll(() => calls(page, "save")).toHaveLength(1);
  await expect(page.getByRole("alert")).toContainText("请检查");

  await page.evaluate(() => {
    (window as any).rejectApply = false;
  });
  await row(page, "M07").getByRole("switch").check();
  await expect.poll(() => calls(page, "save")).toHaveLength(2);
  await expect.poll(() => calls(page, "apply")).toHaveLength(2);
  await expect(button(page, "重试")).toHaveCount(0);
});

test("会话版本变化撤销一次性操作的确认，重新执行使用新版本", async ({
  page,
}) => {
  await open(page);
  await battle(page);
  const run = row(page, "M08").getByRole("button", { name: "执行" });
  await run.click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.evaluate(() => {
    (window as any).data.session.active.generation = 12;
  });
  await expect(page.getByRole("dialog")).toBeHidden();
  expect(await calls(page, "apply")).toEqual([]);
  await run.click();
  await button(page, "确认执行").click();
  expect((await calls(page, "apply"))[0].request.generation).toBe(13);
  expect(await calls(page, "save")).toEqual([]);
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
  await expect(button(page, "应用到游戏")).toHaveCount(0);
  await expect
    .poll(() => page.evaluate(() => (window as any).data.saved.display))
    .toMatchObject({ E02: 39, E07: { hud: false, clash: false } });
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
  await expect(input).toHaveValue("");
  expect(await calls(page, "save")).toEqual([]);
  expect(await calls(page, "apply")).toEqual([]);
  await search.fill("添加状态");
  await expect(row(page, "A24").getByRole("textbox")).toHaveValue("保留内容");
  await display.click();
  await button(page, "请检查己方伤害倍率").click();
  await expect(search).toHaveValue("");
  await expect(input).toBeFocused();
  await input.fill("150");
  await expect.poll(() => calls(page, "apply")).toHaveLength(1);
  await tab(page, "画面与体验");
  const shake = page.getByRole("spinbutton", { name: "画面震动" });
  await shake.fill("");
  await expect(button(page, "请检查画面震动")).toBeVisible();
  await page.getByRole("switch", { name: "精确胜率" }).check();
  await expect.poll(() => calls(page, "apply")).toHaveLength(2);
  expect((await calls(page, "apply"))[1].request.draft).toEqual({
    display: { E01: true },
  });
  await expect(shake).toHaveValue("");
  await shake.fill("100");
  await expect(button(page, "请检查画面震动")).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("连续输入合并，应用期间仍能修改，最终以最新输入为准", async ({ page }) => {
  await open(page);
  const shake = page.getByRole("spinbutton", { name: "画面震动" });
  await page.evaluate(() => {
    (window as any).stallApply = true;
  });
  await shake.fill("30");
  await expect.poll(() => calls(page, "apply")).toHaveLength(1);
  await expect(shake).toBeEnabled();
  await shake.fill("31");
  await shake.fill("32");
  await shake.fill("100");
  await page.getByRole("switch", { name: "精确胜率" }).check();
  await page.evaluate(() => {
    (window as any).stallApply = false;
    (window as any).releaseApply();
  });
  await expect
    .poll(() => calls(page, "apply"))
    .toEqual([
      {
        request: {
          generation: 8,
          confirmed: false,
          actions: [],
          draft: { display: { E02: 30 } },
        },
      },
      {
        request: {
          generation: 9,
          confirmed: false,
          actions: [],
          draft: { display: { E02: 100, E01: true } },
        },
      },
    ]);
  await expect(shake).toHaveValue("100");
  expect((await calls(page, "save")).map((p) => p.draft)).toEqual([
    { display: { E02: 30 } },
    { display: { E02: 100, E01: true } },
  ]);
});

test("等待启动时切页也能同步新设置，只应用用户改动的项目", async ({ page }) => {
  const data = snapshot();
  const active = data.session.active;
  data.session.phase = "waitingForMode";
  data.session.active = null;
  data.saved.mods.M07 = true;
  await open(page, data);
  await page.getByRole("spinbutton", { name: "画面震动" }).fill("45");
  await page.locator("nav").getByText("任务中心").click();
  await expect
    .poll(() => calls(page, "save"))
    .toEqual([
      {
        draft: { display: { E02: 45 } },
        revocation: 0,
        gameDir: data.environment.gameDir,
      },
    ]);
  expect(await calls(page, "apply")).toHaveLength(0);
  await page.evaluate((active) => {
    Object.assign((window as any).data.session, { active, phase: "connected" });
  }, active);
  await expect
    .poll(() => calls(page, "apply"))
    .toEqual([
      {
        request: {
          generation: 8,
          confirmed: false,
          draft: { display: { E02: 45 } },
          actions: [],
        },
      },
    ]);
  await page.locator("nav").getByText("游戏增强").click();
  await expect(page.getByRole("spinbutton", { name: "画面震动" })).toHaveValue(
    "45",
  );
  await button(page, "刷新状态").click();
  expect(await calls(page, "apply")).toHaveLength(1);
});

test("写入失败保留输入，重试成功后才应用", async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    (window as any).rejectSave = true;
  });
  const toggle = page.getByRole("switch", { name: "精确胜率" });
  await toggle.check();
  await expect(page.getByRole("alert")).toContainText("无法读写设置");
  await expect(toggle).toBeChecked();
  expect(await calls(page, "apply")).toEqual([]);
  await page.evaluate(() => {
    (window as any).rejectSave = false;
  });
  await button(page, "重试").click();
  await expect.poll(() => calls(page, "apply")).toHaveLength(1);
  await expect(button(page, "重试")).toHaveCount(0);
});

test("立即关窗也写入并应用最后一次数值", async ({ page }) => {
  await open(page);
  await page.getByRole("spinbutton", { name: "画面震动" }).evaluate((input) => {
    const shake = input as HTMLInputElement;
    shake.focus();
    shake.value = "57";
    shake.dispatchEvent(new Event("input", { bubbles: true }));
    document.querySelector<HTMLButtonElement>('[title="关闭窗口"]')!.click();
  });
  await expect
    .poll(() => page.evaluate(() => (window as any).atClose?.saved.display.E02))
    .toBe(57);
  expect(await calls(page, "apply")).toEqual([
    {
      request: {
        generation: 8,
        confirmed: false,
        draft: { display: { E02: 57 } },
        actions: [],
      },
    },
  ]);
});

test("全局急停取消排队中的修改，之后恢复连接也不重放", async ({ page }) => {
  const data = snapshot();
  data.session.phase = "paused";
  await open(page, data);
  await battle(page);
  const toggle = row(page, "M07").getByRole("switch");
  await toggle.check();
  await expect.poll(() => calls(page, "save")).toHaveLength(1);
  await page.evaluate(() => {
    const d = (window as any).data;
    d.revocation++;
    d.saved.mods.M07 = false;
    d.hotkey.lastTriggeredAt++;
    d.realEnabled = false;
    d.session.active = null;
    d.session.phase = "stopped";
  });
  await button(page, "刷新状态").click();
  await expect(toggle).not.toBeChecked();
  await page.evaluate((active) => {
    const d = (window as any).data;
    d.realEnabled = true;
    Object.assign(d.session, { phase: "connected", active });
  }, data.session.active);
  await button(page, "刷新状态").click();
  expect(await calls(page, "save")).toHaveLength(1);
  expect(await calls(page, "apply")).toEqual([]);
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
          controls.bottom <= content.top + 1 &&
          content.bottom <= window.innerHeight + 1
        );
      });
      expect(fits, name + " 的默认内容应完整显示在状态栏下方").toBeTruthy();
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
