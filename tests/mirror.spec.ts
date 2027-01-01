import { expect, test, type Page } from "@playwright/test";

async function openMirror(page: Page, provider: "steam" | "apple") {
  await page.addInitScript((provider) => {
    const config = { theme: "dark", game: "", source: "au" };
    const state = {
      account: "Dante",
      providers: ["steam", "google", "apple"],
      pendingProvider: "",
      browser: null as { provider: string } | null,
      phase: "session",
      uid: "18••••23",
      game: {
        has_binding: true,
        session_status: "EXPIRED",
        auth_provider: provider,
        can_auto_renew: provider === "apple",
        automation_paused: provider === "apple",
        last_verified_at: "",
      },
      settings: {
        hosting: false,
        auto: false,
        minimize: false,
        start: false,
        reduced: false,
      } as Record<string, boolean>,
      connected: true,
      compatible: true,
      latency: 22,
      installed: true,
      steam: true,
      running: false,
    };
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke(command: string, params: any) {
          if (command === "mirror") {
            const r = params.request;
            switch (r.action) {
              case "state":
              case "init":
              case "diagnose":
                break;
              case "refresh":
                state.providers = ["steam"];
                break;
              case "preference":
                state.settings[r.key] = r.on;
                break;
              case "reauth":
                state.game.session_status = "ACTIVE";
                break;
              case "logout":
                state.phase = "login";
                state.account = "";
                state.uid = "";
                break;
              case "browser":
                state.browser = { provider: r.provider };
                break;
              case "cancel":
                state.browser = null;
                state.pendingProvider = "";
                state.phase = "login";
                break;
              case "steam":
                state.phase = "register";
                state.uid = "11••••33";
                break;
              case "register":
                state.phase = "welcome";
                state.account = r.account;
                break;
              case "finish":
                state.phase = "session";
                break;
              case "disconnect":
                return null;
              default:
                throw Error("Unexpected mirror operation " + r.action);
            }
            return structuredClone(state);
          }
          if (command === "dropped" || params.action === "ready") return null;
          if (params.action === "save")
            Object.assign(config, params.args.config);
          if (params.action === "snapshot" || params.action === "save")
            return {
              config: { ...config },
              history: [],
              fonts: [],
              installed: [],
              network: [],
            };
          throw Error("Unexpected action: " + params.action);
        },
      },
    });
  }, provider);
  await page.goto("/");
  await page.locator("nav").getByText("镜之种").click();
}

test("mirror IPC, custody, login and theme changes", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await openMirror(page, "steam");
  const nav = page.locator("nav");
  const bough = page.locator(".bough");
  await expect(bough).toBeVisible();
  const canvas = bough.locator("canvas");
  await expect(bough.locator("img.rendered")).toHaveCount(1);
  const painted = () =>
    canvas.evaluate((el: HTMLCanvasElement) => {
      const ctx = el.getContext("2d")!;
      const pixels = ctx.getImageData(0, 0, el.width, el.height).data;
      return pixels.some((v, i) => i % 4 === 3 && v > 180);
    });
  await expect.poll(painted).toBe(true);
  for (const [width, height] of [
    [880, 610],
    [1160, 770],
    [1440, 900],
  ]) {
    await page.setViewportSize({ width, height });
    expect(
      await page
        .locator("main")
        .evaluate(
          (el) =>
            el.scrollWidth <= el.clientWidth &&
            el.scrollHeight <= el.clientHeight,
        ),
    ).toBeTruthy();
  }
  await page.getByTitle("切换主题").click();
  await expect(bough).toHaveCount(0);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.getByTitle("切换主题").click();
  await expect(bough).toBeVisible();
  await expect.poll(painted).toBe(true);
  const hosting = page.getByRole("switch", { name: "后台托管" });
  await expect(page.getByText("已过期", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "更新认证" }).click();
  await page.getByRole("button", { name: "使用 Steam 验证" }).click();
  await expect(page.getByText("有效", { exact: true })).toBeVisible();
  await hosting.check();
  await page.getByText("托管设置", { exact: true }).click();
  await expect(
    page.getByRole("switch", { name: "关窗后继续托管" }),
  ).toBeChecked();
  await page.getByRole("switch", { name: "自动更新登录态" }).check();
  await page.getByText("状态概览").click();
  await expect(page.getByText("关闭窗口后继续运行")).toBeVisible();
  await page.getByRole("button", { name: "查看诊断" }).click();
  await page.getByRole("button", { name: "重新检查" }).click();
  await expect(page.getByText(/检查完成/)).toBeVisible();
  await nav.getByText("设置", { exact: true }).click();
  await page.getByText("资源与其他工具").click();
  await expect(
    page.getByRole("heading", { name: "工具", exact: true }),
  ).toBeVisible();
  await nav.getByText("镜之种").click();
  await page.getByText("状态概览").click();
  await expect(hosting).toBeChecked();
  await expect.poll(painted).toBe(true);
  const click = (name: string) =>
    page.getByRole("button", { name, exact: true }).click();
  const logout = async () => {
    await click("账号管理");
    await click("退出登录");
    await click("确认退出登录");
  };
  await logout();
  await expect(hosting).toBeDisabled();
  await expect(page.getByRole("button", { name: /密码登录/ })).toHaveCount(0);
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
  const picker = page.getByRole("button", { name: "选择登录方式" });
  const menu = page.getByRole("menu", { name: "登录方式" });
  const option = (name: string) => menu.getByRole("menuitemradio", { name });
  const steam = page.getByRole("button", { name: "Steam 登录" });
  await expect(steam).toBeVisible();
  await expect(menu).toBeHidden();
  await picker.press("ArrowDown");
  await expect(option("Steam")).toBeFocused();
  await expect(option("Steam")).toBeChecked();
  await page.keyboard.press("Escape");
  await expect(picker).toBeFocused();
  await expect(menu).toBeHidden();
  for (const name of ["Google", "Apple"]) {
    await picker.click();
    await option(name).click();
    await expect(menu).toBeHidden();
    await expect(page.getByText(/请在系统浏览器中完成/)).toHaveCount(0);
    await click(name + " 登录");
    await expect(
      page.getByText(`请在系统浏览器中完成 ${name} 授权`),
    ).toBeVisible();
    await click("取消授权");
    await expect(page.getByText(/请在系统浏览器中完成/)).toHaveCount(0);
  }
  await picker.click();
  await expect(option("Apple")).toBeChecked();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await click("开始验证");
  await expect(
    page.getByText(/请在系统浏览器中完成 Google 授权/),
  ).toBeVisible();
  await click("取消授权");
  await click("刷新状态");
  await expect(steam).toBeVisible();
  await picker.click();
  await expect(option("Google")).toBeDisabled();
  await expect(option("Apple")).toBeDisabled();
  await page.keyboard.press("ArrowDown");
  await expect(option("Steam")).toBeFocused();
  await page.getByRole("heading", { name: "镜之种" }).click();
  await expect(menu).toBeHidden();
  await click("Steam 登录");
  await click("使用 Steam 验证");
  await expect(
    page.getByText(/账号和密码用于登录镜之种网页工作台/),
  ).toBeVisible();
  await page.getByLabel("账号", { exact: true }).fill("Manager");
  await page.getByLabel("密码", { exact: true }).fill("test-password");
  await page.getByLabel("确认密码").fill("mismatch");
  await click("注册并绑定");
  await expect(page.getByText("两次输入的密码不一致")).toBeVisible();
  await page.getByLabel("确认密码").fill("test-password");
  await click("注册并绑定");
  await click("完成设置");
  await expect(page.getByText("Manager", { exact: true })).toBeVisible();
  await logout();
  await expect(steam).toBeVisible();
  await expect(page.locator('input[type="password"]')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test("restored Apple session renews without another login", async ({
  page,
}) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await openMirror(page, "apple");
  const click = (name: string) =>
    page.getByRole("button", { name, exact: true }).click();
  await expect(page.getByText("游戏认证 · Apple")).toBeVisible();
  await expect(page.getByText(/可以直接续期/)).toBeVisible();
  await click("更新认证");
  await expect(page.getByText(/使用现有 Apple 授权/)).toBeVisible();
  await click("立即续期");
  await expect(page.getByText("有效", { exact: true })).toBeVisible();
  await expect(page.getByText(/请在系统浏览器中完成/)).toHaveCount(0);
  await click("账号管理");
  await click("注销账号");
  await click("继续注销");
  await expect(page.getByRole("button", { name: "永久注销" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await click("账号管理");
  await click("断开 Neo，保留登录");
  await expect(page.getByText("已断开 Neo，本机登录已保留。")).toBeVisible();
  expect(errors).toEqual([]);
});
