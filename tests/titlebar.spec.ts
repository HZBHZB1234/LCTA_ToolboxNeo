import { expect, test } from "@playwright/test";

test("窗口操作同步系统状态，关闭前写入最后一次修改", async ({ page }) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await page.addInitScript(() => {
    let maximized = false;
    let closeRequested: () => Promise<void>;
    const events: string[] = [];
    (window as any).events = events;
    (window as any).__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" } },
      transformCallback: (callback: unknown) => callback,
      invoke: async (cmd: string, data: any = {}) => {
        switch (cmd) {
          case "plugin:event|listen":
            if (data.event === "tauri://close-requested") {
              closeRequested = () => data.handler({ event: data.event });
            }
            return 1;
          case "plugin:window|is_maximized":
            return maximized;
          case "plugin:window|toggle_maximize":
            maximized = !maximized;
            window.dispatchEvent(new Event("resize"));
            return;
          case "plugin:window|minimize":
          case "plugin:window|destroy":
            events.push(cmd);
            return;
          case "plugin:window|close":
            events.push(cmd);
            return closeRequested();
          case "execute":
            if (data.action === "snapshot")
              return {
                version: "0.6.0",
                config: { theme: "dark" },
                installed: [],
                history: [],
                network: [],
              };
            if (data.action === "save") {
              events.push(data.args.config.theme);
              return { config: { ...data.args.config } };
            }
        }
        return null;
      },
    };
  });
  await page.goto("/");
  const bar = page.getByRole("banner");
  await expect(bar).toHaveAttribute("data-tauri-drag-region", "deep");
  await page.locator("nav").getByText("设置").click();
  await page.locator("main").evaluate((el) => el.scrollTo(0, el.scrollHeight));
  expect(await bar.boundingBox()).toMatchObject({
    x: 0,
    y: 0,
    width: 880,
    height: 48,
  });
  await expect(bar).toContainText("设置");
  await bar.getByTitle("最小化").click();
  await bar.getByTitle("最大化").click();
  await bar.getByTitle("还原").click();
  await expect(bar.getByTitle("最大化")).toBeVisible();
  // One turn, so the autosave debounce cannot fire before the close request.
  await bar.evaluate((el) => {
    el.querySelector<HTMLButtonElement>('[title="切换主题"]')!.click();
    el.querySelector<HTMLButtonElement>('[title="关闭窗口"]')!.click();
  });
  await expect
    .poll(() => page.evaluate(() => (window as any).events))
    .toEqual([
      "plugin:window|minimize",
      "plugin:window|close",
      "light",
      "plugin:window|destroy",
    ]);
});

test("初始化失败时仍可操作窗口", async ({ page }) => {
  await page.addInitScript(() => {
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async () => {
        throw new Error("读取失败");
      },
    };
  });
  await page.goto("/");
  await expect(page.getByRole("status")).toContainText("读取失败");
  await expect(page.getByTitle("刷新")).toBeHidden();
  await page.getByTitle("关闭窗口").click({ trial: true });
});
