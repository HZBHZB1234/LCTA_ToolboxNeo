import { expect, test, type Page } from "@playwright/test";

async function open(page: Page, mode = "idle") {
  await page.addInitScript((mode) => {
    const defaults = () => ({
      display: { precise: false, shake: 100 },
      pace: 1,
      selfCheck: false,
    });
    let id = 0;
    const state: any = {
      running: mode !== "idle",
      simulated: mode,
      traces: ["PortableLethe", "BepInEx"],
      installed: true,
      nativeAvailable: true,
      preferences: {
        schema: 1,
        configRevision: 0,
        installationId: "fixture",
        display: defaults().display,
      },
      session: null,
    };
    const app = {
      version: "0.6.0",
      valid: true,
      config: { theme: "dark", game: "fixture", source: "au", style: {} },
      installed: [],
      languages: [],
      history: [],
      memory: 0,
      network: [],
      fonts: [],
      active: "",
      steam: "",
    };
    const api: any = { state, calls: [], hold: false, failStop: false };
    (window as any).fixture = api;
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (cmd: string, p: any) => {
          if (cmd === "task" || cmd === "dropped") return null;
          if (cmd === "execute") {
            if (p.action === "save") Object.assign(app.config, p.args.config);
            api.calls.push(p.action);
            return ["save", "snapshot"].includes(p.action)
              ? structuredClone(app)
              : null;
          }
          const op = cmd.replace("game_enhancement_", "");
          api.calls.push(op);
          if (op === "state" || op === "preflight")
            return structuredClone(state);
          if (op === "real_consent") {
            state.realEnabled = p.enabled;
            return { installationId: "fixture", enabled: p.enabled };
          }
          if (op === "hotkey") {
            state.hotkey = {
              enabled: p.enabled,
              registered: p.enabled,
              conflict: false,
              combo: "Ctrl+Alt+Backspace",
              presses: 0,
            };
            return structuredClone(state.hotkey);
          }
          if (op === "save") {
            api.saved = JSON.parse(JSON.stringify(p));
            state.preferences.display = api.saved.display;
            state.preferences.configRevision++;
            return structuredClone(state.preferences);
          }
          if (op === "preview") {
            state.session = {
              sessionId: String(++id),
              phase: "ready",
              seq: 1,
              revision: 0,
              events: 1,
              options: defaults(),
              error: null,
            };
          }
          const s = state.session;
          if (op === "apply" || op === "pause") {
            const next = structuredClone(s);
            next.options =
              op === "pause"
                ? defaults()
                : JSON.parse(JSON.stringify(p.change.options));
            next.revision++;
            next.seq++;
            next.phase = op === "pause" ? "ready" : "active";
            if (!next.options.selfCheck) next.practice = undefined;
            else {
              next.practice ??= { settings: {}, elapsedMs: 0, startedMs: 0 };
              const edit = p.change.trial;
              if (edit?.choice)
                next.practice.settings[edit.id] = structuredClone(edit.choice);
              else if (edit) delete next.practice.settings[edit.id];
            }
            if (api.hold)
              return new Promise((resolve) => {
                api.release = () => resolve(next);
              });
            if (api.reject) throw new Error("版本已变化，请刷新");
            Object.assign(s, next);
          }
          if (op === "stop") {
            if (api.failStop) throw new Error("断线");
            s.phase = "inert";
            delete s.practice;
            s.options = defaults();
            s.seq++;
          }
          if (op === "session" && api.old) return structuredClone(api.old);
          return structuredClone(s);
        },
      },
    });
  }, mode);
  await page.goto("/#game-enhancement");
  await expect(page.getByRole("heading", { name: "游戏增强" })).toBeVisible();
  await expect(page.getByText("开始离线演练")).toBeEnabled();
}
for (const [width, height] of [
  [1160, 770],
  [880, 610],
]) {
  test("离线页面与目录 " + width, async ({ page }) => {
    // Includes the initial Vite dependency transform on cold Windows runners.
    test.slow();
    await page.setViewportSize({ width, height });
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page);
    for (const section of ["增强", "修改", "安全"])
      await expect(
        page.locator("h2").filter({ hasText: section }),
      ).toBeVisible();
    await expect(page.getByRole("status").first()).toContainText("游戏未运行");
    await expect(page.locator(".game-status")).toHaveCSS("position", "static");
    await expect(page.getByText("PortableLethe · BepInEx")).toBeVisible();
    await expect(page.getByLabel("面板自检")).toBeDisabled();
    await expect(page.getByRole("button", { name: "紧急关闭" })).toBeDisabled();
    await page.getByTitle("切换主题").click();
    await expect(page.locator("html")).toHaveAttribute("data-mode", "light");
    await page.screenshot({ path: "test-results/ge-light-" + width + ".png" });
    await page.getByText("功能目录").click();
    await page.getByLabel("功能分类").selectOption("自实现");
    await expect(page.locator(".records>div")).toHaveCount(48);
    await page.getByLabel("搜索功能").fill("a09");
    await expect(page.getByText("异常隔离与自检")).toBeVisible();
    expect(
      await page
        .locator("main")
        .evaluate((el) => el.scrollWidth <= el.clientWidth),
    ).toBe(true);
    await page.locator("nav").getByText("文本增强").click();
    await expect(page.locator(".game-page")).toHaveCount(0);
    await page.locator("nav").getByText("游戏增强").click();
    await expect(page.getByText("开始离线演练")).toBeEnabled();
  });
}
for (const [mode, label] of [
  ["unmanaged", "未注入"],
  ["injected", "已注入"],
  ["fault", "异常"],
]) {
  test("模拟状态 " + label, async ({ page }) => {
    await open(page, mode);
    await expect(page.locator(".game-status")).toContainText(label);
    await expect(page.getByText("浏览器模拟")).toBeVisible();
    await page.getByText("检查环境").click();
    await page.getByTitle("刷新").click();
    expect(
      await page.evaluate(() => (window as any).fixture.calls),
    ).not.toContain("preview");
  });
}
test("显示偏好与演练独立，刷新保留草稿", async ({ page }) => {
  await open(page);
  await page.getByLabel("精准胜率").check();
  await page.getByLabel("镜头震动幅度").press("ArrowLeft");
  await page.getByTitle("刷新").click();
  await expect(page.getByLabel("精准胜率")).toBeChecked();
  await page.getByText("保存偏好", { exact: true }).click();
  await expect(page.getByText("偏好已保存")).toBeDisabled();
  expect(await page.evaluate(() => (window as any).fixture.saved)).toEqual({
    installationId: "fixture",
    expectedConfigRevision: 0,
    display: { precise: true, shake: 95 },
  });
  await page.getByText("开始离线演练").click();
  await page.getByText("应用到演练").click();
  await expect(page.getByText("已同步")).toBeVisible();
  await page.getByText("全部停用").click();
  await expect(page.getByText("演练就绪")).toBeVisible();
  await expect(page.getByLabel("精准胜率")).toBeChecked();
  expect(
    await page.evaluate(() => (window as any).fixture.calls),
  ).not.toContain("enhance");
});
test("自检依赖、取消、恢复与新会话", async ({ page }) => {
  await open(page);
  await page.getByText("开始离线演练").click();
  const pace = page.getByRole("button", { name: "2×" });
  await expect(pace).toBeDisabled();
  await page.getByLabel("面板自检").click();
  await expect(page.getByLabel("面板自检")).toBeChecked();
  await pace.click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(pace).toBeFocused();
  expect(
    await page.evaluate(() =>
      (window as any).fixture.calls.filter((x: string) => x === "apply"),
    ),
  ).toHaveLength(1);
  await pace.click();
  await page.getByRole("button", { name: "确认", exact: true }).click();
  await expect(pace).toHaveAttribute("aria-pressed", "true");
  await page.getByLabel("面板自检").click();
  await page.getByRole("button", { name: "确认", exact: true }).click();
  await expect(pace).toHaveAttribute("aria-pressed", "false");
  await page.locator("nav").getByText("首页").click();
  await page.getByText("紧急关闭演练").click();
  await page.locator("nav").getByText("游戏增强").click();
  await page.getByRole("button", { name: "重新演练" }).click();
  await expect(page.getByLabel("面板自检")).not.toBeChecked();
});
test("普通请求阻塞时急停优先，迟到回执无法解锁", async ({ page }) => {
  await open(page);
  await page.getByText("开始离线演练").click();
  await page.evaluate(() => {
    (window as any).fixture.hold = true;
  });
  await page.getByLabel("面板自检").click();
  await expect(page.getByText("等待回执")).toBeVisible();
  await expect(page.getByLabel("面板自检")).not.toBeChecked();
  await page.getByText("紧急关闭").click();
  await expect(page.getByText("已停用", { exact: true })).toBeVisible();
  await page.evaluate(() => (window as any).fixture.release());
  await expect(page.getByLabel("面板自检")).toBeDisabled();
  await expect(page.getByLabel("面板自检")).not.toBeChecked();
  await expect(page.getByRole("button", { name: "重新演练" })).toBeEnabled();
});
test("拒绝原因可见，急停未确认时保持锁定", async ({ page }) => {
  await open(page);
  await page.getByText("开始离线演练").click();
  await page.evaluate(() => {
    Object.assign((window as any).fixture, { failStop: true, reject: true });
  });
  await page.getByLabel("面板自检").click();
  await expect(page.getByRole("alert")).toContainText("版本已变化");
  await page.getByText("紧急关闭").click();
  await expect(page.getByRole("alert")).toContainText("急停未确认");
  await page.getByTitle("刷新").click();
  await expect(page.getByLabel("面板自检")).toBeDisabled();
  await expect(page.getByText("重新演练")).toHaveCount(0);
});
test("轮询丢弃旧会话与过期状态", async ({ page }) => {
  await open(page);
  await page.getByText("开始离线演练").click();
  await page.getByLabel("面板自检").click();
  await expect(page.getByLabel("面板自检")).toBeChecked();
  for (const oldSession of [true, false]) {
    const count = await page.evaluate((oldSession) => {
      const api = (window as any).fixture;
      api.old = structuredClone(api.state.session);
      api.old.options.selfCheck = false;
      if (oldSession) {
        api.old.sessionId = "previous";
        api.old.seq = 99;
      } else api.old.seq = 0;
      return api.calls.filter((v: string) => v === "session").length;
    }, oldSession);
    await expect
      .poll(() =>
        page.evaluate(
          () =>
            (window as any).fixture.calls.filter((v: string) => v === "session")
              .length,
        ),
      )
      .toBeGreaterThan(count);
    await expect(page.getByLabel("面板自检")).toBeChecked();
  }
});

test("浏览器独立预览", async ({ page }) => {
  test.skip(!!process.env.NEO_TEST_DIST, "仅开发服务提供预览");
  await page.goto("/?state=injected#game-enhancement");
  await expect(page.locator(".game-status")).toContainText("已注入");
  await page.getByText("开始离线演练").click();
  await page.getByLabel("面板自检").click();
  await expect(page.getByRole("button", { name: "2×" })).toBeEnabled();
});

test("E12 主题撤销与 B15 估算不依赖会话", async ({ page }) => {
  await open(page);
  const theme = page.getByLabel("松林主题预览");
  await theme.check();
  await expect(page.locator("html")).toHaveClass(/neo-forest-preview/);
  await theme.uncheck();
  await expect(page.locator("html")).not.toHaveClass(/neo-forest-preview/);
  await theme.check();
  await page.getByLabel("图式周进度估算").check();
  await page.getByLabel("当前进度").fill("488");
  await page.getByLabel("单局参考值").fill("230");
  await expect(page.getByText("还差 512 · 约 3 局")).toBeVisible();
  await page.getByLabel("单局参考值").fill("0");
  await expect(page.getByText(/请填写单局参考值/)).toBeVisible();
  await page.locator("nav").getByText("首页").click();
  await expect(page.locator("html")).not.toHaveClass(/neo-forest-preview/);
});
test("真实许可与演练隔离、功能回读及缩放互斥", async ({ page }) => {
  await open(page);
  await expect(page.getByLabel("锁定技能缩放")).toBeDisabled();
  await page.evaluate(() => {
    (window as any).fixture.state.realEnabled = false;
  });
  await page.getByText("检查环境").click();
  await page.getByLabel("允许下次加载").click();
  await expect(page.getByLabel("允许下次加载")).toBeChecked();
  await page.evaluate(() => {
    const state = (window as any).fixture.state;
    state.running = true;
    state.real = { sessionId: "real", active: true, stage: "ready" };
    state.session = {
      sessionId: "real",
      phase: "ready",
      seq: 1,
      revision: 0,
      events: 1,
      options: {
        display: { precise: false, shake: 100 },
        pace: 1,
        selfCheck: false,
        features: {},
      },
      feedback: { receipts: {}, panel: {} },
    };
  });
  await page.getByText("检查环境").click();
  await expect(page.getByText("游戏已连接")).toBeVisible();
  await expect(page.getByLabel("离线行为演练")).toHaveCount(0);
  await expect(page.getByLabel("面板自检")).toBeDisabled();
  await expect(page.getByLabel("战斗界面分组显隐")).toBeDisabled();
  await page.getByLabel("技能缩放比例").click();
  await expect(page.getByLabel("变焦百分比")).toHaveValue("60");
  await page.getByLabel("锁定技能缩放").click();
  await expect(page.getByLabel("技能缩放比例")).not.toBeChecked();
  await expect(page.getByLabel("锁定技能缩放")).toBeChecked();
  await page.getByLabel("战斗单位查看").click();
  await page.evaluate(() => {
    const s = (window as any).fixture.state.session;
    s.seq++;
    s.feedback = {
      receipts: {
        E03: { error: "field_not_found", hits: 0 },
        E09: { error: null, hits: 1 },
      },
      panel: {
        unit: {
          id: 7,
          hp: 13,
          max_hp: 30,
          sp: -2,
          max_sp: 45,
          faction: 0,
          age_ms: 20,
        },
      },
    };
  });
  await expect(page.getByText("我方 #7")).toBeVisible();
  await expect(page.getByText("导出单位快照")).toHaveAttribute(
    "download",
    "neo-unit.json",
  );
  await expect(page.getByLabel("功能日志")).toContainText("field_not_found");
  await expect(page.getByLabel("功能日志")).toContainText("命中 1");
  await page.getByText("全部停用").click();
  await expect(page.getByLabel("锁定技能缩放")).not.toBeChecked();
});

test("演练确认、单项调整、拒绝隔离、切页与全体复位", async ({ page }) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await open(page);
  await page.getByText("开始离线演练").click();
  await page.getByLabel("面板自检").click();
  const panel = page.getByLabel("离线行为演练");
  await panel.getByRole("button", { name: "伤害" }).click();
  const output = panel.getByLabel("己方伤害倍率");
  await output.click();
  const confirm = page.getByRole("button", { name: "确认演练" });
  await page.getByLabel("输出百分比").fill("100001");
  await expect(confirm).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(output).not.toBeChecked();
  await output.click();
  await page.getByLabel("输出百分比").fill("300");
  await confirm.click();
  await expect(output).toBeChecked();
  await expect(panel.getByLabel("样例对照")).toContainText("16 → 56");
  await panel.getByText(/300 · 调整/).click();
  await page.getByLabel("输出百分比").fill("500");
  await confirm.click();
  await expect(panel.getByLabel("样例对照")).toContainText("16 → 96");
  await page.evaluate(() => {
    (window as any).fixture.reject = true;
  });
  await panel.getByLabel("我方生命保护").click();
  await confirm.click();
  await expect(page.getByRole("alert")).toContainText("版本已变化");
  await expect(panel.getByLabel("我方生命保护")).not.toBeChecked();
  await expect(output).toBeChecked();
  await page.evaluate(() => {
    (window as any).fixture.reject = false;
  });
  await page.locator("nav").getByText("首页").click();
  await page.locator("nav").getByText("游戏增强").click();
  await panel.getByRole("button", { name: /伤害/ }).click();
  await expect(output).toBeChecked();
  await panel.scrollIntoViewIfNeeded();
  await page.screenshot({ path: "test-results/ge-practice.png" });
  expect(
    await page
      .locator("main")
      .evaluate((el) => el.scrollWidth <= el.clientWidth),
  ).toBe(true);
  await output.click();
  await expect(output).not.toBeChecked();
  await expect(panel.getByLabel("样例对照")).not.toContainText("16 →");
  await panel.getByRole("button", { name: "资源" }).click();
  await panel.getByLabel("本地物品调整").click();
  await page.getByRole("spinbutton", { name: "数量", exact: true }).fill("-1");
  await expect(confirm).toBeDisabled();
  await page.getByLabel("演练选项").selectOption({ label: "全部 +10000" });
  await confirm.click();
  await expect(panel.getByLabel("样例对照")).toContainText("10004 / 10012");
  await panel.getByLabel("指定树苗次数").click();
  await confirm.click();
  await expect(panel.getByLabel("指定树苗次数")).toBeChecked();
  await page.getByText("全部停用").click();
  await expect(panel).toHaveCount(0);
  await page.getByLabel("面板自检").click();
  await expect(panel).toContainText("0 项开启");
});

test("演练速度快捷键与急停会清空未提交的演练对话框", async ({ page }) => {
  await open(page);
  await page.getByText("开始离线演练").click();
  await page.getByLabel("面板自检").click();
  await page.keyboard.press("Control+Shift+s");
  await expect(page.getByLabel("自定义", { exact: true })).toBeFocused();
  await page.getByLabel("自定义", { exact: true }).fill("4");
  await page.getByText("应用倍率").click();
  await page.getByRole("button", { name: "确认", exact: true }).click();
  await expect(page.locator(".pace-input + p")).toContainText("虚拟时间");
  await page.getByRole("heading", { name: "游戏增强", exact: true }).click();
  await page.keyboard.press("Control+s");
  await expect(
    page.getByRole("button", { name: "1×", exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  await page.getByLabel("剧情自动跳过").click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Control+Alt+Backspace");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByText("已停用", { exact: true })).toBeVisible();
  await expect(page.getByLabel("离线行为演练")).toHaveCount(0);
});

async function openRealSession(page: Page) {
  await open(page);
  await page.evaluate(() => {
    (window as any).fixture.state.realEnabled = false;
  });
  await page.getByRole("button", { name: "检查环境" }).click();
  await page.getByLabel("允许下次加载").click();
  await page.evaluate(() => {
    const state = (window as any).fixture.state;
    state.running = true;
    state.real = { sessionId: "real", active: true, stage: "ready" };
    state.session = {
      sessionId: "real",
      phase: "ready",
      seq: 1,
      revision: 0,
      events: 1,
      options: {
        display: { precise: false, shake: 100 },
        pace: 1,
        selfCheck: false,
        features: {},
        mods: {
          storySkip: false,
          timeScale: 0,
          paralyzeFix: null,
          damageDealt: null,
          damageTaken: null,
          damageLayer: 0,
          allyProtect: false,
          spProtect: false,
          sanityLock: false,
          clashBonus: null,
          coinBonus: null,
          killOnHit: false,
          spawnKill: false,
          danteKeep: false,
          autoBattle: false,
          unlockSkins: false,
          coinFix: 0,
          rpgAttackAdd: null,
          rpgAttackSet: null,
          rpgSpeed: null,
          autoSubmit: null,
          autoTarget: false,
          action: null,
        },
        security: {
          input: { mode: 0, mouseReal: 0, mouseSynth: 0, keyReal: 0, keySynth: 0, jitter: 0 },
          outbound: { input: false, battleReport: false, settlement: false, other: false },
          panelCheck: false,
        },
      },
      feedback: {
        receipts: {},
        panel: {},
        mods: { timeScale: 0, selectedUnit: 0, allies: 0, enemies: 0, note: "" },
      },
    };
  });
  await page.getByRole("button", { name: "检查环境" }).click();
  await expect(page.getByText("游戏已连接")).toBeVisible();
  await page.evaluate(() => {
    const inv = (window as any).__TAURI_INTERNALS__.invoke;
    (window as any).sent = [];
    (window as any).__TAURI_INTERNALS__.invoke = async (cmd: string, p: any) => {
      if (cmd === "game_enhancement_apply")
        (window as any).sent.push(JSON.parse(JSON.stringify(p.change)));
      return inv(cmd, p);
    };
  });
}

test("真实修改面板：分组、确认应用、动作回执与恢复默认", async ({ page }) => {
  await openRealSession(page);
  await expect(page.getByLabel("实机功能修改")).toBeVisible();
  await expect(page.getByLabel("离线行为演练")).toHaveCount(0);
  await page.getByLabel("剧情自动跳过").check();
  await page.getByRole("button", { name: "应用修改" }).click();
  await expect(page.getByText("确认修改游戏状态")).toBeVisible();
  await expect(page.locator(".changes")).toContainText("剧情自动跳过：开启");
  await page.getByRole("button", { name: "确认应用" }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).sent.at(-1)?.options?.mods?.storySkip,
      ),
    )
    .toBe(true);
  expect(
    await page.evaluate(() => (window as any).sent.at(-1)?.confirmed),
  ).toBe(true);
  // 单位动作：执行并自动清空一次性 action。
  await page.getByRole("tab", { name: "单位" }).click();
  await page.getByRole("button", { name: "执行 己方全体回血" }).click();
  await expect(
    page.getByRole("dialog").getByText("己方全体回血"),
  ).toBeVisible();
  await page.getByRole("button", { name: "执行动作" }).click();
  await expect
    .poll(() =>
      page.evaluate(() =>
        (window as any).sent.some(
          (c: any) => c.options?.mods?.action?.kind === "healAll",
        ),
      ),
    )
    .toBe(true);
  await expect
    .poll(() =>
      page.evaluate(() => {
        const sent = (window as any).sent as any[];
        const at = sent.findIndex(
          (c) => c.options?.mods?.action?.kind === "healAll",
        );
        return (
          at >= 0 &&
          sent.slice(at + 1).some((c) => c.options?.mods?.action === null)
        );
      }),
    )
    .toBe(true);
  // 回执页显示读回信息。
  await page.getByRole("tab", { name: "回执" }).click();
  await expect(page.getByLabel("修改回读")).toContainText("时间倍率");
  await page.getByRole("tab", { name: "时间" }).click();
  // 恢复默认。
  await page.getByRole("button", { name: "恢复默认" }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as any).sent.at(-1)?.options?.mods?.storySkip,
      ),
    )
    .toBe(false);
  await page.getByLabel("防误触锁定").check();
  await expect(page.getByLabel("剧情自动跳过")).toBeDisabled();
  await page.getByLabel("防误触锁定").uncheck();
  await expect(page.getByLabel("剧情自动跳过")).toBeEnabled();
});

test("真实修改热键变速确认与修改变更回读", async ({ page }) => {
  await openRealSession(page);
  await page.getByRole("heading", { name: "游戏增强", exact: true }).click();
  await page.keyboard.press("Control+s");
  await expect(page.getByText("开启全局变速")).toBeVisible();
  await page.getByRole("button", { name: "确认 2×" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).sent.at(-1)?.options?.mods?.timeScale),
    )
    .toBe(200);
  await page.keyboard.press("Control+s");
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).sent.at(-1)?.options?.mods?.timeScale),
    )
    .toBe(0);
  await page.evaluate(() => {
    const s = (window as any).fixture.state.session;
    s.seq++;
    s.revision++;
    s.feedback = {
      receipts: { M04: { error: null, hits: 3, value: 40 } },
      panel: {},
      mods: { timeScale: 200, selectedUnit: 5, allies: 2, enemies: 3, note: "healAll:2" },
    };
  });
  await page.getByRole("button", { name: "检查环境" }).click();
  await page.getByRole("tab", { name: "回执" }).click();
  await expect(page.getByLabel("修改回读")).toContainText("2.00×");
  await expect(page.getByLabel("修改回读")).toContainText("healAll:2");
  await expect(page.getByLabel("修改回执")).toContainText("命中 3");
  await expect(page.getByLabel("修改回执")).toContainText("值 40");
});

test("安全设置：输入统计模式、出网净化确认、读回与恢复默认", async ({ page }) => {
  await openRealSession(page);
  const panel = page.getByLabel("安全设置");
  await expect(panel).toBeVisible();
  await expect(panel).toContainText("环境检查：正常");

  // 自动模式：真实计数保留、合成归零；开启需要确认。
  await page.getByLabel("输入统计模式").selectOption("1");
  await page.getByRole("button", { name: "应用安全设置" }).click();
  await expect(page.getByText("确认安全设置")).toBeVisible();
  await expect(page.locator(".changes")).toContainText("输入统计模式：关闭 → 自动");
  await page.getByRole("button", { name: "确认安全应用" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).sent.at(-1)?.options?.security?.input?.mode),
    )
    .toBe(1);
  expect(
    await page.evaluate(() => (window as any).sent.at(-1)?.confirmed),
  ).toBe(true);

  // 手动模式参数与边界。
  await page.getByLabel("输入统计模式").selectOption("2");
  await page.getByLabel("鼠标真实计数").fill("300");
  await page.getByLabel("键盘真实计数").fill("50");
  await page.getByLabel("抖动上限").fill("20");
  await page.getByRole("button", { name: "应用安全设置" }).click();
  await page.getByRole("button", { name: "确认安全应用" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const sec = (window as any).sent.at(-1)?.options?.security;
        return sec?.input?.mode === 2 && sec?.input?.mouseReal === 300 && sec?.input?.jitter === 20;
      }),
    )
    .toBe(true);
  await page.getByLabel("抖动上限").fill("51");
  await page.getByRole("button", { name: "应用安全设置" }).click();
  await expect(page.getByRole("alert").filter({ hasText: "安全参数超出允许范围" })).toBeVisible();
  await page.getByLabel("抖动上限").fill("20");

  // 出网净化按域开关：输入统计、战报、关卡结算与 RPG 存档。
  await page.getByLabel("出网净化·输入统计").check();
  await page.getByLabel("出网净化·战报").check();
  await page.getByLabel("出网净化·关卡结算").check();
  await page.getByLabel("出网净化·RPG 存档").check();
  await page.getByRole("button", { name: "应用安全设置" }).click();
  await expect(page.locator(".changes")).toContainText("出网净化·战报：关 → 开");
  await expect(page.locator(".changes")).toContainText("出网净化·关卡结算：关 → 开");
  await expect(page.locator(".changes")).toContainText("出网净化·RPG 存档：关 → 开");
  await page.getByRole("button", { name: "确认安全应用" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const o = (window as any).sent.at(-1)?.options?.security?.outbound;
        return (
          !!o?.input &&
          !!o?.battleReport &&
          !!o?.stage &&
          !!o?.rpg &&
          !o?.settlement &&
          !o?.other
        );
      }),
    )
    .toBe(true);

  // 回读与回执。
  await page.evaluate(() => {
    const s = (window as any).fixture.state.session;
    s.seq++;
    s.revision++;
    s.feedback = {
      receipts: {
        X01: { error: null, hits: 12 },
        "X02-in": { error: null, hits: 2 },
        "X02-battle": { error: "method_not_found" },
      },
      panel: {},
      mods: { timeScale: 0, selectedUnit: 0, allies: 0, enemies: 0, note: "" },
      security: {
        inputMode: 2,
        inputReady: true,
        mouseReal: 305,
        mouseSynth: 9,
        keyReal: 51,
        keySynth: 2,
        jitter: 20,
        outboundInput: true,
        outboundBattle: false,
      },
    };
  });
  await page.getByRole("button", { name: "检查环境" }).click();
  await expect(page.getByLabel("输入来源统计一致性 X01")).toContainText("手动");
  await expect(page.getByLabel("输入来源统计一致性 X01")).toContainText("命中 12");
  await expect(page.getByLabel("输入来源统计一致性 X01")).toContainText("305/9");
  await expect(page.getByLabel("出网数据净化 X02")).toContainText("失败 · method_not_found");

  // 实机自检开关随安全设置提交。
  await page.getByLabel("实机自检").check();
  await page.getByRole("button", { name: "应用安全设置" }).click();
  await expect(page.getByText("确认安全设置")).toBeVisible();
  await page.getByRole("button", { name: "确认安全应用" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).sent.at(-1)?.options?.security?.panelCheck),
    )
    .toBe(true);

  // 恢复默认无需确认。
  await page.getByRole("button", { name: "恢复安全默认" }).click();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const sec = (window as any).sent.at(-1)?.options?.security;
        return (
          sec?.input?.mode === 0 &&
          sec?.outbound?.input === false &&
          sec?.outbound?.battleReport === false &&
          sec?.panelCheck === false
        );
      }),
    )
    .toBe(true);
});

test("安全面板：风险环境限制修改、全局热键冲突提示与面板快捷键诊断", async ({ page }) => {
  await openRealSession(page);
  // 风险环境：未验证加载器 + 真机会话 → 修改项锁定并显示原因。
  await page.evaluate(() => {
    const state = (window as any).fixture.state;
    state.risk = { level: "blocked", reasons: ["unverified_loader"] };
    state.hotkey = {
      enabled: true,
      registered: false,
      conflict: true,
      combo: "Ctrl+Alt+Backspace",
      presses: 0,
      lastError: "hotkey_conflict",
    };
  });
  await page.getByRole("button", { name: "检查环境" }).click();
  await expect(page.getByLabel("风险环境")).toContainText("已限制");
  await expect(page.getByLabel("剧情自动跳过")).toBeDisabled();
  await expect(page.getByLabel("全局急停热键状态")).toContainText("冲突");

  // 全局热键开关持久化命令。
  await page.getByRole("checkbox", { name: "全局急停热键" }).uncheck();
  await expect
    .poll(() =>
      page.evaluate(() => (window as any).fixture.state.hotkey?.enabled),
    )
    .toBe(false);
  await expect(page.getByLabel("全局急停热键状态")).toContainText("已关闭");

  // S11 面板快捷键诊断只记录计数与原因分类。
  await page.getByRole("heading", { name: "游戏增强", exact: true }).click();
  await page.keyboard.press("Control+Shift+S");
  await expect(page.getByLabel("面板诊断与隐私")).toContainText("已响应 1");
  await expect(page.getByLabel("面板诊断与隐私")).toContainText("聚焦倍率");
  await page.getByRole("button", { name: "检查环境" }).click();
  await expect(page.locator(".risk.blocked")).toContainText("未验证的加载器");
});

test("离线会话不提供安全参数并显示未启用原因", async ({ page }) => {
  await open(page);
  await expect(page.getByLabel("安全设置")).toContainText("离线演练不接受安全参数");
  await expect(page.getByLabel("输入统计模式")).toBeDisabled();
  await expect(page.getByLabel("出网净化·输入统计")).toBeDisabled();
  await expect(page.getByRole("button", { name: "应用安全设置" })).toBeDisabled();
});
