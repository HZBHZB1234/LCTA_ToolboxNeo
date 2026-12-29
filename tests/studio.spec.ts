import { test, expect, type Page } from "@playwright/test";
import catalog from "../crates/engine/src/providers/catalog.json" with { type: "json" };

type Options = {
  count?: number;
  loggedIn?: boolean;
  simple?: boolean;
  dark?: boolean;
  long?: boolean;
  many?: boolean;
  burst?: boolean;
  pending?: boolean;
};
async function start(page: Page, options: Options = {}) {
  await page.addInitScript(
    ({ catalog, options }) => {
      const names = ["DeepSeek", "Google Gemini", "OpenAI", "智谱 AI"];
      const kinds = ["deepseek", "gemini", "openai", "zhipu"];
      const accounts = names.map((name, i) => ({
        name: options.long ? name + " · " + "长期翻译账号".repeat(10) : name,
        kind: kinds[i],
        model: options.long
          ? "test/" + "sample-model-".repeat(18)
          : ["deepseek-v4-flash", "gemini-2.5-flash", "gpt-4.1", "glm-4.5"][i],
        models: [],
        id: "test" + i,
        protocol: "openai",
        recent: [],
        favorites: [],
        prices: {},
        concurrency: 6,
        updated: 0,
        timeout: 90,
        rpm: 0,
        tpm: 0,
        endpoint: "https://example.org/v1",
        reasoning: "auto",
        workspace: "",
      }));
      if (options.many)
        for (let i = 4; i < 14; i++)
          accounts.push({
            ...accounts[0],
            id: "test" + i,
            name: "账号 " + (i + 1),
          });
      const state = {
        version: "0.6.0",
        config: {
          game: "E:/Games/Limbus Company",
          source: "au",
          theme: options.dark ? "dark" : "light",
          timeout: 90,
          lang: "kr",
          model: options.loggedIn ? accounts[0].model : "",
          mode: "standard",
          concurrency: 6,
          command_palette: !options.simple,
          translation_canvas: !options.simple,
          configured: true,
          progress_window: true,
          crash_logs: true,
        },
        root: "AppData/LCTA_ToolboxNeo",
        valid: true,
        installed: ["LLC_zh-CN"],
        active: "LLC_zh-CN",
        packages: ["LCTAAU_2026.12.28"],
        fonts: ["Example.ttf"],
        network: [],
        history: [
          { name: "rules", ok: true, at: 1798514621, message: "完成" },
          {
            name: "scan",
            ok: true,
            at: 1798464621,
            message: "发现 4 处待处理",
          },
          { name: "open", ok: true, at: 1798464514, message: "完成" },
        ],
        memory: 1582,
        steam: "neo.exe -launcher %command%",
        services: {
          catalog,
          accounts: options.loggedIn ? accounts : [],
          active: options.loggedIn ? accounts[0].id : "",
          parallel: !!options.many,
          fallback: !!options.loggedIn,
          backups: options.many
            ? accounts.slice(1).map((a) => a.id)
            : options.loggedIn
              ? ["test1", "test2"]
              : [],
        },
        gaps: {
          active: "LLC_zh-CN",
          files: Array.from({ length: 180 }, (_, i) => ({
            name: "KR_Skills_" + i + ".json",
            count: i + 1,
          })),
          count: 16290,
          skipped: 0,
          changed: 14,
        },
        project: false,
        stylePending: false,
      };
      const demo = () => {
        const rows = Array.from({ length: options.count ?? 152 }, (_, i) => ({
          label: "/dataList/=" + (1201 + i) + "/levelList/=4/desc",
          group: "/dataList/=" + (1201 + i),
          path: "/dataList/" + i + "/desc",
          kind: "技能",
          speaker: "",
          kr: "[OnSucceedAttack] 다음 턴에 진동 3 부여, 진동 횟수 +2 증가",
          en:
            i === 0
              ? "[OnSucceedAttack] Inflict 3 Tremor and +2 Tremor Count next turn"
              : "Coin Power +" + i,
          jp: "[OnSucceedAttack] 次のターンに振動3を付与し、振動回数を2増加",
          cn:
            i === 0
              ? "[OnSucceedAttack] 下回合使目标增加3级[Vibration]强度并对目标施加2层[Vibration]"
              : i % 7 === 0 && options.pending
                ? ""
                : i % 3 === 0
                  ? "共鸣"
                  : "若自身的速度值不低于10，则使本技能的硬币威力+" + i,
          method:
            i % 7 === 0 && options.pending
              ? ""
              : i % 3 === 0
                ? "记忆"
                : i % 2 === 0
                  ? "模型"
                  : "句型",
          issues: i === 2 && options.pending ? ["数值、符号或百分比变化"] : [],
          hints: i === 0 ? { Tremor: "震颤", Count: "层数" } : undefined,
        }));
        return {
          file: options.long
            ? "技能原文".repeat(28) + ".json"
            : "Skills_Example.json",
          rows,
          sample: true,
          terms: 2,
          glossary: { OnSucceedAttack: "命中时", Vibration: "震颤" },
        };
      };
      let project: ReturnType<typeof demo>,
        resolveJob: ((value: unknown) => void) | undefined;
      const recorder = ((window as any).log = [] as any[]);
      const api = state.services;
      const traffic = {
        requests: 6,
        replies: 4,
        reviews: 1,
        terms: 1,
        memory: 42,
        rules: 6,
        tokens: 4550,
        switches: 1,
        last: {
          provider: "test1",
          from: "DeepSeek",
          to: "Google Gemini",
          model: "gemini-2.5-flash",
          reason: "HTTP 429",
        },
      };
      let serial = 0;
      const burst = () => {
        serial += 6;
        const lanes = accounts.slice(0, 3).map((a) => ({
          ...a,
          peak: 6,
          active: 6,
          requests: serial / 3 + 6,
          replies: serial / 3,
          rows: serial / 3,
          tokens: serial * 10,
          ms: 110,
          limit: 6,
          waiting: false,
          disabled: false,
          errors: 0,
        }));
        const tape = Array.from({ length: 6 }, (_, i) => ({
          seq: serial + i - 5,
          id: lanes[i % 3].id,
          phase: "翻译",
          count: 1,
          ms: 110,
          text: "模拟译文 " + (serial + i - 5),
        }));
        return {
          traffic: {
            ...traffic,
            last: null,
            requests: 18 + serial,
            replies: serial,
            network: { lanes, parallel: true, tape },
          },
          stage: "翻译中",
          percent: 55,
          cancel: false,
          stats: {
            completed: 76,
            total: 152,
            active: 18,
            limit: 18,
            speed: 210,
            eta: 1,
          },
        };
      };
      Object.defineProperty(window, "__TAURI_INTERNALS__", {
        value: {
          invoke: async (cmd: string, params: any) => {
            if (cmd === "task") {
              if (params.cancel) {
                recorder.push(["cancel"]);
                resolveJob?.({ ...project, traffic });
              }
              if (options.burst) return burst();
              return {
                traffic,
                stage: "Google Gemini · 76/152 · 并发 2/6",
                percent: 50,
                cancel: params.cancel,
                stats: {
                  speed: 22.2,
                  completed: 76,
                  total: 152,
                  active: 2,
                  limit: 6,
                  eta: 4,
                },
              };
            }
            if (cmd !== "execute") return null;
            const a = params.action,
              b = params.args;
            recorder.push([a, structuredClone(b)]);
            if (a === "snapshot") return structuredClone(state);
            if (a === "save") {
              Object.assign(state.config, structuredClone(b.config));
              if ("highlight" in b.config) state.stylePending = true;
              return structuredClone({
                config: state.config,
                stylePending: state.stylePending,
              });
            }
            if (a === "enhance") {
              if ((window as any).holdEnhance)
                await new Promise(
                  (resolve) => ((window as any).releaseEnhance = resolve),
                );
              state.active = "Neo_enhanced";
              state.project = state.stylePending = false;
              return {};
            }
            if (a === "provider") {
              if (b.op === "routing") {
                api.active = b.id;
                api.backups = b.backups;
                api.fallback = b.enabled;
                api.parallel = !!b.parallel;
                for (const item of b.settings ?? [])
                  Object.assign(accounts.find((p) => p.id === item.id)!, item);
              }
              if (b.op === "activate") api.active = b.id;
              state.config.model =
                accounts.find((v) => v.id === api.active)?.model || "";
              return {};
            }
            if (a === "open" || a === "demo") {
              state.project = true;
              project = demo();
              return structuredClone(project);
            }
            if (a === "review") {
              if ((window as any).fail) {
                throw Error("保存未完成");
              }
              const changes = b.edits.map((item: any) => {
                const { index, text } = item;
                const row = project.rows[index];
                if (
                  item.before !== row.cn ||
                  item.label !== row.label ||
                  item.source !== row.kr
                )
                  throw Error("过期修订");
                const patch = {
                  index,
                  cn: text,
                  issues: text.includes("错误") ? ["标签顺序错误"] : [],
                  method: "人工",
                };
                Object.assign(row, patch);
                return patch;
              });
              return { changes, memory: ++state.memory };
            }
            if (a === "project") return structuredClone(project);
            if (a === "translate")
              return new Promise((resolve) => {
                resolveJob = resolve;
                (window as any).finish = () =>
                  resolve({ ...structuredClone(project), traffic });
              });
            if (a === "rules") return structuredClone(project);
            return {};
          },
        },
      });
    },
    { catalog, options },
  );
  await page.goto("/");
  await expect(page.locator(".dashboard")).toBeVisible();
  await goto(page, "翻译工作台");
}
async function goto(page: Page, title: string) {
  if (await page.getByLabel("页面导航").isVisible())
    await page.getByLabel("页面导航").click();
  await page.locator("nav").getByText(title, { exact: true }).click();
}
const button = (page: Page, name: string) =>
  page.getByRole("button", { name, exact: true });
const text = (page: Page) => page.getByRole("textbox", { name: "中文译稿" });
async function demo(page: Page) {
  await button(page, "试用技能示例").click();
  await expect(page.locator(".feed-title")).toContainText("离线示例");
}
async function editor(page: Page) {
  await button(page, "校对译稿").click();
  await expect(text(page)).toBeVisible();
}

test("drafts survive navigation, insertions, stale failures and atomic multi-save", async ({
  page,
}) => {
  await start(page);
  await demo(page);
  await editor(page);
  await text(page).fill("甲乙");
  await text(page).evaluate((el: HTMLTextAreaElement) =>
    el.setSelectionRange(1, 1),
  );
  await page.getByTitle("插入 [OnSucceedAttack]").click();
  await expect(text(page)).toHaveValue("甲[OnSucceedAttack]乙");
  await page.keyboard.press("Alt+ArrowDown");
  await text(page).fill("第二条");
  await goto(page, "设置");
  await goto(page, "翻译工作台");
  await expect(text(page)).toHaveValue("第二条");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(text(page)).toHaveValue("甲[OnSucceedAttack]乙");
  await button(page, "未保存").click();
  await expect(page.locator(".row-item")).toHaveCount(2);
  await button(page, "打开原文").click();
  await expect(page.getByRole("dialog")).toContainText("2 条译稿");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.evaluate(() => {
    (window as any).fail = true;
  });
  await page.keyboard.press("Control+Shift+s");
  await expect(page.locator(".status.error")).toContainText("保存未完成");
  await expect(page.locator(".row-item")).toHaveCount(2);
  await page.evaluate(() => {
    (window as any).fail = false;
  });
  await page.keyboard.press("Control+Shift+s");
  await expect(page.locator(".row-item")).toHaveCount(0);
  const requests = await page.evaluate(() => (window as any).log);
  expect(requests.at(-1)[0]).toBe("review");
  expect(requests.at(-1)[1].edits).toHaveLength(2);
  expect(requests.filter((r: any) => r[0] === "snapshot")).toHaveLength(2);
  await button(page, "全部").click();
  await expect(text(page)).toHaveValue("甲[OnSucceedAttack]乙");
  await text(page).fill("错误");
  await text(page).press("Control+Enter");
  await expect(page.locator(".diagnosis")).toContainText("标签顺序错误");
  await expect(text(page)).toHaveValue("错误");
  await text(page).fill("修正");
  await text(page).press("Control+Enter");
  await expect(text(page)).toHaveValue("第二条");
  await expect(button(page, "导出")).toBeDisabled();
});

test("network wires, active fallback and no request until confirmation", async ({
  page,
}) => {
  await start(page, { loggedIn: true, pending: true });
  await demo(page);
  await expect(page.locator(".wire")).toHaveCount(15);
  await expect(page.locator('[data-node="primary"] img')).toHaveAttribute(
    "data-brand",
    "deepseek",
  );
  await expect(page.locator('[data-node="backup"] img')).toHaveAttribute(
    "data-brand",
    "gemini",
  );
  await button(page, "精校").click();
  await expect(button(page, "精校")).toHaveAttribute("aria-pressed", "true");
  await button(page, "模型翻译").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("DeepSeek");
  await expect(dialog).toContainText("Google Gemini");
  await expect(dialog).toContainText("可能产生费用");
  expect(
    await page.evaluate(() =>
      (window as any).log.some((r: any) => r[0] === "translate"),
    ),
  ).toBe(false);
  await dialog.getByText("继续").click();
  await expect(page.locator(".feed-title .changing")).toContainText("429");
  await expect(page.locator('[data-node="backup"]')).toHaveClass(/inUse/);
  await expect(page.locator(".packet").first()).toBeAttached();
  expect(
    await page
      .locator(".packet")
      .first()
      .evaluate((n) => getComputedStyle(n).offsetPath),
  ).toContain("path(");
  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(page.locator(".packet")).toHaveCount(0);
  await button(page, "取消").click();
  await expect(page.locator(".feedline")).toContainText("翻译完成");
  await expect(page.locator(".route-meters")).toContainText("4,550");
  await page.locator('[data-node="memory"]').click();
  await expect(page.locator(".rail .scope")).toContainText("翻译记忆");
  await expect(page.locator(".translation-head")).toContainText("记忆");
});

test("change the priority by pointer and keyboard, remove and reconnect a route", async ({
  page,
}) => {
  await start(page, { loggedIn: true });
  await button(page, "配置路由").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.locator("li")).toHaveCount(3);
  const grip = button(page, "移动 OpenAI");
  await grip.dragTo(button(page, "移动 DeepSeek"));
  await expect(dialog.locator("li").first()).toContainText("OpenAI");
  await button(page, "移动 DeepSeek").press("ArrowUp");
  await expect(dialog.locator("li").first()).toContainText("DeepSeek");
  await button(page, "断开 OpenAI").click();
  await button(page, "连接 智谱 AI").click();
  await button(page, "上移 Google Gemini").click();
  await button(page, "保存线路").click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('[data-node="primary"]')).toContainText(
    "Google Gemini",
  );
  await expect(page.locator('[data-node="backup"]')).toContainText("DeepSeek");
  expect(
    await page.evaluate(
      () =>
        (window as any).log.filter((r: any) => r[0] === "provider").at(-1)[1],
    ),
  ).toEqual({
    op: "routing",
    id: "test1",
    backups: ["test0", "test3"],
    enabled: true,
  });
});

test("50k virtual queue handles keyboard, cancelled searches and empty filters", async ({
  page,
}) => {
  const failures: string[] = [];
  page.on("pageerror", (e) => failures.push(e.message));
  await start(page, { count: 50_000, pending: true });
  await demo(page);
  await editor(page);
  expect(await page.locator(".row-item").count()).toBeLessThan(35);
  await page.locator(".queue").press("End");
  await expect(page.locator(".row-item[aria-selected=true]")).toContainText(
    "50000",
  );
  await page.keyboard.press("Control+f");
  const field = page.getByPlaceholder("搜索文本或 ID");
  await expect(field).toBeFocused();
  await field.fill("Coin Power");
  await field.fill("not present");
  await field.fill("Coin Power +49998");
  await expect(page.locator(".row-item")).toHaveCount(1);
  await expect(page.locator(".row-item")).toContainText("49999");
  await field.fill("nothing fits");
  await expect(page.locator(".row-item")).toHaveCount(0);
  await field.press("Escape");
  await expect(page.locator(".row-item").first()).toBeVisible();
  await button(page, "待复核").click();
  await expect(page.locator(".row-item")).toHaveCount(1);
  await expect(page.locator(".diagnosis")).toContainText("数值");
  await page.keyboard.press("Control+Shift+f");
  await expect(page.locator(".top nav")).toBeHidden();
  await expect(page.locator(".top .wordmark")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator(".top nav")).toBeVisible();
  expect(failures).toEqual([]);
});

test("shortcut palette, reduced motion, provider artwork and batch filtering", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page);
  await page.keyboard.press("Control+k");
  const search = page.getByPlaceholder("搜索页面和操作");
  await expect(search).toBeFocused();
  await search.fill("设置");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.locator('[data-node="primary"]').click();
  const icons = page.locator(".service-grid img");
  await expect(icons).toHaveCount(18);
  await expect
    .poll(() =>
      icons.evaluateAll((list) =>
        list.every((el) => (el as HTMLImageElement).naturalWidth > 0),
      ),
    )
    .toBeTruthy();
  await page.keyboard.press("Escape");
  await button(page, "批量任务").click();
  await page.getByPlaceholder("搜索缺失文件").fill("_179.json");
  await button(page, "全选").click();
  await expect(button(page, "打开缺失条目")).toBeEnabled();
  await button(page, "打开缺失条目").click();
  await expect(page.getByRole("dialog")).toContainText("文件数 1");
  await page.keyboard.press("Escape");
});

test("layout adapts without clipped content or offscreen actions", async ({
  page,
}) => {
  test.setTimeout(90_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page, { loggedIn: true, long: true, pending: true });
  await demo(page);
  for (const [width, height] of [
    [1440, 900],
    [1160, 770],
    [1024, 700],
    [880, 610],
    [768, 680],
    [390, 844],
    [320, 644],
  ]) {
    await page.setViewportSize({ width, height });
    const fits = async (name: string) => {
      await page.evaluate(() => document.fonts.ready);
      const failures = await page
        .locator(
          "main, .top, .system-line, .network-toolbar,.mesh,.engine-row,.desk,.rail,.document,.translation,.actions,.feed-card,dialog[open]>section",
        )
        .evaluateAll((nodes) =>
          nodes
            .filter(
              (el) => el.clientWidth && el.scrollWidth - el.clientWidth > 2,
            )
            .map((n) => [n.className, n.scrollWidth, n.clientWidth]),
        );
      expect.soft(failures, name + " width " + width).toEqual([]);
    };
    await fits("network");
    await expect(page.locator(".wire")).toHaveCount(15);
    if (width >= 880)
      await expect(page.locator(".feed-card")).toBeInViewport({ ratio: 0.99 });
    await button(page, "配置路由").click();
    await fits("route dialog");
    await page.keyboard.press("Escape");
    await editor(page);
    await fits("editor");
    if (width >= 880)
      await expect(button(page, "保存并检查")).toBeInViewport({ ratio: 0.99 });
    await button(page, "返回翻译网络").click();
    for (const title of [
      "首页",
      "汉化管理",
      "文本增强",
      "启动器",
      "任务中心",
      "设置",
      "翻译工作台",
    ]) {
      await goto(page, title);
      await fits(title);
    }
  }
});

test("custom cards move with their links, persist and reset", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1160, height: 770 });
  await start(page, { loggedIn: true });
  await demo(page);
  const card = page.locator('[data-node="kr"]'),
    link = page.locator('[data-from="kr"] path');
  const before = await card.boundingBox();
  const originalPath = await link.getAttribute("d");
  await page.mouse.move(before!.x + 35, before!.y + 22);
  await page.mouse.down();
  await page.mouse.move(before!.x + 75, before!.y + 36, { steps: 12 });
  await page.mouse.up();
  await expect(page.locator(".desk")).toBeHidden();
  expect((await card.boundingBox())!.x).toBeCloseTo(before!.x + 40, 0);
  expect(await link.getAttribute("d")).not.toEqual(originalPath);
  await card.click({ button: "right" });
  const dialog = page.getByRole("dialog", { name: "自定义画布" });
  await dialog.getByLabel("卡片名称").fill("韩文脚本");
  await dialog.getByLabel("青色").click();
  await dialog.getByLabel("隐藏 日文").click();
  await dialog.getByText("完成", { exact: true }).click();
  await expect(card).toContainText("韩文脚本");
  await expect(page.locator('[data-node="jp"]')).toHaveCount(0);
  await page.reload();
  await goto(page, "翻译工作台");
  await expect(card).toContainText("韩文脚本");
  await expect
    .poll(async () => Math.abs((await card.boundingBox())!.x - before!.x - 40))
    .toBeLessThan(2);
  await button(page, "自定义画布").click();
  await dialog.getByText("环绕核心").click();
  await dialog.getByText("恢复默认布局").click();
  await dialog.getByText("完成", { exact: true }).click();
  await expect(page.locator('[data-node="jp"]')).toBeVisible();
  await expect(card).toContainText("韩文");
  await expect
    .poll(async () => (await card.boundingBox())!.x)
    .toBeCloseTo(before!.x, 0);
  await button(page, "锁定布局").click();
  await card.press("Alt+ArrowRight");
  expect((await card.boundingBox())!.x).toBeCloseTo(before!.x, 0);
  await button(page, "解锁布局").click();
  await card.press("Alt+ArrowRight");
  expect((await card.boundingBox())!.x).toBeCloseTo(before!.x + 10, 0);
});

test("parallel mode configures each connected model and discloses all destinations", async ({
  page,
}) => {
  await start(page, { loggedIn: true, pending: true });
  await demo(page);
  await button(page, "配置路由").click();
  const d = page.getByRole("dialog");
  await button(page, "并行分流").click();
  await button(page, "配置 Google Gemini").click();
  await d.getByLabel("Google Gemini 模型 ID").fill("mock-model");
  await d.getByLabel("Google Gemini 并发上限").fill("0");
  await button(page, "保存线路").click();
  await expect(d.getByRole("alert")).toContainText("整数并发");
  await d.getByLabel("Google Gemini 并发上限").fill("4");
  await button(page, "保存线路").click();
  await expect(page.locator(".worker.inUse")).toHaveCount(3);
  await expect(page.locator('[data-node="backup"]')).toContainText(
    "mock-model",
  );
  await expect(page.locator('[data-node="hub"]')).toContainText("16 并发");
  await button(page, "模型翻译").click();
  await expect(d).toContainText("并行分流");
  await expect(d).toContainText("DeepSeek");
  await expect(d).toContainText("Google Gemini / mock-model");
  await expect(d).toContainText("OpenAI");
  await d.getByText("取消", { exact: true }).click();
  expect(
    await page.evaluate(() =>
      (window as any).log.some((r: any) => r[0] === "translate"),
    ),
  ).toBe(false);
});

test("vertical and horizontal navigation retain icons, layout and selected page", async ({
  page,
}) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page, { loggedIn: true, long: true });
  for (const vertical of [true, false]) {
    await button(page, vertical ? "切换为竖向导航" : "切换为横向导航").click();
    await expect(page.locator("nav button[aria-current]")).toHaveText(
      "翻译工作台",
    );
    await page.reload();
    await expect(page.locator(".shell")).toHaveClass(
      vertical ? /vertical/ : /^shell$/,
    );
    await expect(page.locator("nav button svg:visible")).toHaveCount(7);
    for (const label of [
      "首页",
      "汉化管理",
      "文本增强",
      "启动器",
      "任务中心",
      "设置",
      "翻译工作台",
    ]) {
      await goto(page, label);
      await expect(page.locator("nav button[aria-current]")).toHaveText(label);
      const metrics = await page
        .locator("main,.top,.system-line,.network-toolbar,.mesh")
        .evaluateAll((nodes) =>
          nodes
            .filter((n) => n.scrollWidth > n.clientWidth + 2)
            .map((n) => [n.className, n.scrollWidth, n.clientWidth]),
        );
      expect.soft(metrics, label + " " + vertical).toEqual([]);
    }
    await demo(page);
    await editor(page);
    await expect(button(page, "保存并检查")).toBeInViewport({ ratio: 0.98 });
    await button(page, "返回翻译网络").click();
  }
});
test("local playback runs without network actions, then restores the active draft", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1160, height: 770 });
  await start(page);
  const log = () =>
    page.evaluate(() => (window as any).log.map((item: any) => item[0]));
  const before = await log();
  await button(page, "并发回放").click();
  await expect(page.getByText("离线回放", { exact: true })).toBeVisible();
  await expect(page.locator(".worker .transmitting")).toHaveCount(3);
  await expect(page.locator(".packet-preview")).toHaveCount(3);
  await button(page, "并发监视器").click();
  await expect(page.locator(".monitor .workers-live .detail-line")).toHaveCount(
    3,
  );
  await expect(page.locator(".monitor .entry").first()).toBeVisible();
  await button(page, "关闭监视器").click();
  await button(page, "停止回放").click();
  await expect(page.locator(".worker .transmitting")).toHaveCount(0);
  expect(await log()).toEqual(before);
  await demo(page);
  await editor(page);
  await text(page).fill("保留原有草稿");
  await button(page, "返回翻译网络").click();
  await button(page, "并发监视器").click();
  await button(page, "播放离线并发演示").click();
  await expect(page.getByText("离线回放", { exact: true })).toBeVisible();
  await goto(page, "设置");
  await goto(page, "翻译工作台");
  await expect(page.getByText("离线回放", { exact: true })).toHaveCount(0);
  await editor(page);
  await expect(text(page)).toHaveValue("保留原有草稿");
  expect(await log()).toEqual([...before, "demo", "snapshot"]);
});

test("live wire geometry and all modal transitions respect reduced motion and keyboard escape", async ({
  page,
}) => {
  await start(page, { loggedIn: true });
  const mesh = page.locator(".mesh");
  const node = page.locator('[data-node="hub"]');
  const endpoint = () =>
    page.locator('[data-from="hub"][data-to="primary"] path').getAttribute("d");
  const initial = await endpoint();
  await node.press("Alt+ArrowRight");
  expect(await endpoint()).not.toEqual(initial);
  const box = await mesh.boundingBox();
  const moved = await node.boundingBox();
  expect(moved!.x).toBeGreaterThan(box!.x);
  await button(page, "自定义画布").click();
  await expect(page.getByRole("dialog", { name: "自定义画布" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await button(page, "并发回放").click();
  await expect(page.locator(".packet-preview")).toHaveCount(3);
  await expect(page.locator(".packet,.response")).toHaveCount(0);
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  await button(page, "退出回放").click();
  await page.keyboard.press("Control+Shift+b");
  await expect(page.locator(".shell")).toHaveClass(/vertical/);
  await expect(page.locator("nav button svg:visible")).toHaveCount(7);
});

test("isolated canvas playback allows dragging and watching just one lane", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1160, height: 770 });
  await start(page);
  const card = page.locator('[data-node="kr"]');
  await card.press("Alt+ArrowRight");
  const initial = await card.boundingBox();
  const saved = () =>
    page.evaluate(() => localStorage.getItem("neo.canvas.v1"));
  const before = await saved();
  await button(page, "并发回放").click();
  const rect = (await card.boundingBox())!;
  await page.mouse.move(rect.x + 30, rect.y + 20);
  await page.mouse.down();
  await page.mouse.move(rect.x + 72, rect.y + 39, { steps: 6 });
  await page.mouse.up();
  expect((await card.boundingBox())!.x).toBeCloseTo(rect.x + 42, 0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.locator(".response text").first()).toBeAttached();
  await expect(page.locator(".packet-preview")).toHaveCount(3);
  await page.locator('[data-node="primary"]').click();
  await button(page, "只看 模拟线路 A 的回传").click();
  await button(page, "暂停刷新").click();
  const entries = page.locator(".monitor .entry");
  await expect(entries.first()).toBeVisible();
  const frozen = await entries.allInnerTexts();
  expect(frozen.every((row) => row.includes("模拟线路 A"))).toBeTruthy();
  const replies = page.locator(".readout b").nth(2);
  const n = Number(await replies.innerText());
  await expect
    .poll(async () => Number(await replies.innerText()))
    .toBeGreaterThan(n);
  expect(await entries.allInnerTexts()).toEqual(frozen);
  await button(page, "恢复刷新").click();
  await button(page, "只看 模拟线路 A 的回传").click();
  await expect(entries.filter({ hasText: "模拟线路 B" }).first()).toBeVisible();
  await page.keyboard.press("Escape");
  await button(page, "退出回放").click();
  expect(await saved()).toEqual(before);
  expect((await card.boundingBox())!.x).toBeCloseTo(initial!.x, 0);
});

test("finished work keeps the page and palette chosen while translating", async ({
  page,
}) => {
  await start(page, { loggedIn: true, pending: true });
  await demo(page);
  await button(page, "模型翻译").click();
  await page.getByRole("dialog").getByText("继续").click();
  await expect(page.locator(".feed-title .changing")).toBeVisible();
  await goto(page, "设置");
  await page.keyboard.press("Control+k");
  await page.evaluate(() => (window as any).finish());
  await expect(page.locator(".task-progress")).toBeHidden();
  await expect(
    page.getByRole("dialog", { name: "搜索页面和操作" }),
  ).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("nav button[aria-current=page]")).toHaveText(
    "设置",
  );
  await goto(page, "翻译工作台");
  await expect(page.locator(".feedline")).toContainText("翻译完成");
});

test("patch model cables both ways, undo with Escape and commit only when requested", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1160, height: 770 });
  await start(page, { loggedIn: true });
  const changes = () =>
    page.evaluate(() =>
      (window as any).log.filter(
        ([a, b]: any) => a === "provider" && b.op === "routing",
      ),
    );
  const hub = page.locator('[data-node="hub"]');
  const model = (id: string) => page.locator('[data-account="' + id + '"]');
  await button(page, "画布接线").click();
  await expect(page.locator(".wire")).toHaveCount(3);
  await expect(model("test3")).toHaveAttribute("aria-pressed", "false");
  await model("test3").dragTo(hub);
  await expect(model("test3")).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".wire")).toHaveCount(4);
  await hub.dragTo(model("test1"));
  await expect(model("test1")).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator(".wire")).toHaveCount(3);
  await page.keyboard.press("Escape");
  await expect(page.locator(".patch-tools")).toHaveCount(0);
  expect(await changes()).toEqual([]);
  await button(page, "画布接线").click();
  await model("test1").press("Space");
  await model("test3").click();
  await button(page, "并行分流").click();
  await expect(page.locator(".patch-result")).toContainText(
    "DeepSeek + OpenAI + 智谱 AI",
  );
  await expect(hub).toContainText("18 并发");
  expect(await changes()).toEqual([]);
  await button(page, "应用接线").click();
  await expect(page.locator(".patch-tools")).toHaveCount(0);
  await expect(page.locator(".worker.inUse")).toHaveCount(3);
  await expect(page.locator('[data-node="backup2"]')).toContainText("智谱 AI");
  expect(await changes()).toEqual([
    [
      "provider",
      {
        op: "routing",
        id: "test0",
        backups: ["test2", "test3"],
        enabled: true,
        parallel: true,
      },
    ],
  ]);
  expect(
    await page.evaluate(() =>
      (window as any).log.some(([a]: any) => a === "translate"),
    ),
  ).toBe(false);
});

test("rapid returns finish their journeys and respect hidden text", async ({
  page,
}) => {
  await start(page, { loggedIn: true, pending: true, burst: true });
  await demo(page);
  await button(page, "自定义画布").click();
  await page.getByLabel("显示译文").uncheck();
  await button(page, "完成").click();
  await button(page, "模型翻译").click();
  await page.getByRole("dialog").getByText("继续").click();
  await expect(page.locator(".response")).toHaveCount(3);
  await expect(page.locator(".packet-preview")).toHaveCount(0);
  await expect(page.locator(".feedline")).not.toContainText("模拟译文");
  await expect(page.locator(".response text").first()).toHaveText("1 条");
  await page.evaluate(() => {
    (window as any).delivered = new Set();
    document.addEventListener("animationend", (e) => {
      const element = e.target as SVGElement;
      if (element.matches(".response"))
        (window as any).delivered.add(element.dataset.lane);
    });
  });
  await expect
    .poll(async () => page.evaluate(() => (window as any).delivered.size))
    .toBe(3);
  await button(page, "并发监视器").click();
  await expect(page.locator(".entry").first()).toContainText("模拟译文");
  await button(page, "关闭监视器").click();
  await button(page, "取消").click();
});
test("dense networks keep the toolbar, feed and other controls accessible", async ({
  page,
}) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await start(page, { loggedIn: true, many: true });
  await demo(page);
  await button(page, "切换为竖向导航").click();
  await expect(page.locator(".worker")).toHaveCount(14);
  await page.locator(".worker").last().scrollIntoViewIfNeeded();
  await expect(page.locator(".worker").last()).toBeInViewport({ ratio: 0.97 });
  for (const el of [
    page.locator(".feed-card"),
    page.locator(".network-heading"),
    page.locator(".service-strip"),
  ]) {
    await expect(el).toBeInViewport({ ratio: 0.98 });
  }
  await button(page, "画布接线").click();
  await expect(page.locator(".wire")).toHaveCount(14);
  await page.locator('[data-account="test13"]').click();
  await expect(page.locator(".wire")).toHaveCount(13);
  await button(page, "取消").click();
  await expect(page.locator(".worker")).toHaveCount(14);
});

test("cancel a drag then undo and redo snapped positions across reload", async ({
  page,
}) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 1160, height: 770 });
  await start(page);
  const card = page.locator('[data-node="kr"]');
  const original = await card.boundingBox();
  const drag = async () => {
    await page.mouse.move(original!.x + 22, original!.y + 23);
    await page.mouse.down();
    await page.mouse.move(original!.x + 68, original!.y + 54, { steps: 7 });
    await expect(card).toHaveClass(/moving/);
  };
  await drag();
  await page.keyboard.press("Escape");
  await page.mouse.up();
  expect(await card.boundingBox()).toEqual(original);
  await expect(page.locator("dialog[open]")).toHaveCount(0);
  await button(page, "自定义画布").click();
  await page.getByLabel("吸附网格").check();
  await button(page, "完成").click();
  await drag();
  await page.mouse.up();
  const end = await card.boundingBox();
  const mesh = await page.locator(".mesh").boundingBox();
  expect(Math.round(end!.x - mesh!.x) % 16).toBe(0);
  expect(Math.round(end!.y - mesh!.y) % 16).toBe(0);
  await page.keyboard.press("Control+z");
  expect(await card.boundingBox()).toEqual(original);
  await button(page, "重做画布操作").click();
  expect(await card.boundingBox()).toEqual(end);
  await page.reload();
  await goto(page, "翻译工作台");
  await expect.poll(() => card.boundingBox()).toEqual(end);
  await expect(page.locator(".network-field")).toHaveClass(/snapping/);
});

async function simpleProject(page: Page) {
  await start(page, { simple: true, loggedIn: true, pending: true });
  await expect(page.locator(".simple-desk")).toBeVisible();
  await button(page, "高级设置 · 自定义翻译源").click();
  await button(page, "试用技能示例").click();
  await expect(text(page)).toBeVisible();
}
async function setCanvas(page: Page, canvas: boolean) {
  await goto(page, "设置");
  await page
    .getByRole("checkbox", { name: "翻译工作台画布" })
    .setChecked(canvas);
  await goto(page, "翻译工作台");
  await expect(
    page.locator(canvas ? ".network-field" : ".simple-desk"),
  ).toBeVisible();
}
test("简约与画布来回切换保留校对位置、所有未保存译稿和草稿保护", async ({
  page,
}) => {
  await simpleProject(page);
  await text(page).fill("第一条未保存");
  await page.keyboard.press("Alt+ArrowDown");
  await text(page).fill("第二条未保存");
  await button(page, "返回翻译工作台").click();
  await setCanvas(page, true);
  await editor(page);
  await expect(text(page)).toHaveValue("第二条未保存");
  await page.keyboard.press("Alt+ArrowUp");
  await expect(text(page)).toHaveValue("第一条未保存");
  await button(page, "返回翻译网络").click();
  await setCanvas(page, false);
  await button(page, "打开原文").click();
  await expect(page.getByRole("dialog")).toContainText("2 条译稿尚未保存");
  await button(page, "取消").click();
  await editor(page);
  await expect(text(page)).toHaveValue("第一条未保存");
  await page.keyboard.press("Control+Shift+s");
  await expect(page.locator("footer")).not.toContainText("未保存");
  const calls = await page.evaluate(() =>
    (window as any).log.filter(([action]: string[]) => action === "review"),
  );
  expect(calls).toHaveLength(1);
  expect(calls[0][1].edits.map((r: { text: string }) => r.text)).toEqual([
    "第一条未保存",
    "第二条未保存",
  ]);
});
test("运行中切换画布可查看并发并返回简约版取消，不重复发送", async ({
  page,
}) => {
  await simpleProject(page);
  await button(page, "返回翻译工作台").click();
  await button(page, "模型翻译").click();
  await button(page, "继续").click();
  await expect(page.locator(".run-strip")).toContainText("2 并发");
  await expect(page.locator(".run-strip")).toContainText("22.2 条/秒");
  await expect(
    page.getByRole("progressbar", { name: "任务进度" }),
  ).toHaveAttribute("value", "50");
  await setCanvas(page, true);
  await expect(page.locator(".feed-title .changing")).toContainText("429");
  await setCanvas(page, false);
  await expect(page.locator(".run-strip")).toContainText("4 次响应");
  await button(page, "并发监视器").click();
  await expect(page.getByRole("dialog")).toContainText("DeepSeek");
  await expect(button(page, "播放离线并发演示")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await button(page, "取消").click();
  await expect(page.locator(".run-strip")).toHaveCount(0);
  const jobs = await page.evaluate(() =>
    (window as any).log
      .map((row: any[]) => row[0])
      .filter((a: string) => ["cancel", "translate"].includes(a)),
  );
  expect(jobs).toEqual(["translate", "cancel"]);
});
test("简约版小窗口与长文件名不挤出主要操作", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await start(page, {
    simple: true,
    loggedIn: true,
    long: true,
    pending: true,
  });
  await button(page, "打开原文").click();
  await button(page, "返回翻译工作台").click();
  for (const [width, height] of [
    [1160, 770],
    [880, 610],
    [768, 650],
    [390, 844],
    [320, 644],
  ]) {
    await page.setViewportSize({ width, height });
    await page.evaluate(() => document.fonts.ready);
    const clipped = await page
      .locator(
        "main,.simple-desk,.simple-head,.simple-section,.file-detail,.incremental,.gap-overview,.simple-files,.simple-translation,.engine-row",
      )
      .evaluateAll((nodes) =>
        nodes
          .filter((el) => el.clientWidth && el.scrollWidth > el.clientWidth + 2)
          .map((el) => [el.className, el.clientWidth, el.scrollWidth]),
      );
    expect.soft(clipped, "width " + width).toEqual([]);
    if (width >= 880)
      await expect(button(page, "模型翻译")).toBeInViewport({ ratio: 0.99 });
  }
});
test("没有模型时简约版切换在线翻译只打开配置，不会发出请求", async ({
  page,
}) => {
  await start(page, { simple: true });
  const choice = page.getByLabel("当前翻译模式");
  await expect(choice).toHaveValue("offline");
  await choice.selectOption("quality");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(choice).toHaveValue("offline");
  expect(
    await page.evaluate(() => (window as any).log.map((r: any[]) => r[0])),
  ).toEqual(["snapshot", "ready"]);
});

test("未保存校对阻止更换目录并暂缓增强，保存后只应用一次", async ({ page }) => {
  await simpleProject(page);
  await text(page).fill("保留我的输入");
  await goto(page, "设置");
  const dir = page.locator("#game");
  const game = await dir.inputValue();
  await dir.fill("another-game");
  await dir.press("Enter");
  await expect(
    page.getByText("请先保存未完成的译稿，再更换游戏目录", { exact: false }),
  ).toBeVisible();
  await expect(dir).toHaveValue(game);
  await goto(page, "文本增强");
  await page.getByLabel("强调数值").check();
  await expect(
    page.getByRole("status", { name: "增强应用状态" }),
  ).toContainText("有未保存的译稿");
  await page.evaluate(() => ((window as any).holdEnhance = true));
  await goto(page, "翻译工作台");
  await expect(text(page)).toHaveValue("保留我的输入");
  await button(page, "保存并检查").click();
  await page.waitForFunction(
    () => typeof (window as any).releaseEnhance === "function",
  );
  await expect(text(page)).toHaveAttribute("readonly", "");
  await page.evaluate(() => (window as any).releaseEnhance({}));
  await expect(page.locator("footer")).toContainText("Neo_enhanced");
  await expect(page.locator(".simple-desk")).toBeVisible();
  const actions = await page.evaluate(() =>
    (window as any).log.filter(([a]: string[]) =>
      ["enhance", "review"].includes(a),
    ),
  );
  expect(actions.map((r: any[]) => r[0])).toEqual(["review", "enhance"]);
  expect(actions[0][1].edits[0].text).toBe("保留我的输入");
});
