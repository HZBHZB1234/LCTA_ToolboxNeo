import { expect, test } from "@playwright/test";

test("预下载与 CDN 优选独立，自动写入需要单独启用", async ({ page }) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await page.addInitScript(() => {
    const calls: string[] = [];
    (window as any).cdnCalls = calls;
    const state = {
      version: "0.6.0",
      valid: true,
      config: {
        theme: "light",
        cdn_on_launch: false,
        cdn_auto_apply: false,
        cdn_cache_hours: 12,
      },
      installed: [],
      history: [],
      network: [],
      cdn: {
        current: { "download.limbuscompanycdn.org": "172.64.159.111" },
        results: [
          { ip: "104.18.16.32", ms: 62, speed: 2.3, loss: 0, at: 1 },
          null,
          null,
        ],
      },
    };
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {
        invoke: async (cmd: string, { action, args }: any = {}) => {
          if (cmd !== "execute") return null;
          if (action === "snapshot") return structuredClone(state);
          if (action === "save") {
            Object.assign(state.config, args.config);
            return { config: state.config };
          }
          calls.push(action);
          return {};
        },
      },
    });
  });
  await page.goto("/");
  await page.locator("nav").getByText("设置", { exact: true }).click();
  await page.getByText("资源与其他工具").click();
  const section = page.locator("section.cdn");
  await expect(section).toContainText("172.64.159.111");
  await expect(section).toContainText("104.18.16.32");
  await expect(section).toContainText("有结果尚未写入");
  await expect(
    section.getByRole("button", { name: "写入 hosts" }),
  ).toBeEnabled();
  await expect(
    section.getByRole("button", { name: "移除 CDN 优选" }),
  ).toBeEnabled();
  await section.getByRole("button", { name: "Cloudflare 优选" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("25 个节点");
  await expect(dialog).toContainText("5 秒");
  await expect(dialog).toContainText("流量");
  await expect(dialog).not.toContainText("CloudflareSpeedTest");
  await page.keyboard.press("Escape");
  const advanced = section.locator("summary");
  const auto = section.getByLabel("优选后自动写入 hosts");
  await expect(auto).toBeHidden();
  await advanced.click();
  await expect(auto).not.toBeChecked();
  await auto.check();
  const ttl = section.getByRole("spinbutton");
  await ttl.fill("0");
  await ttl.blur();
  await advanced.click();
  await expect(advanced).toContainText("已开启自动写入 hosts");
  await section.getByRole("button", { name: "一键全优选" }).click();
  await expect(dialog).toContainText("已开启自动写入");
  await expect(dialog).toContainText("DNSPod");
  await expect(dialog).not.toContainText("CloudflareSpeedTest");
  await page.keyboard.press("Escape");
  await section.getByRole("button", { name: "移除 CDN 优选" }).click();
  await expect(page.getByRole("dialog")).toContainText("保留其他 hosts");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "扫描资源", exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).cdnCalls))
    .toContain("bundle_scan");
  expect(
    await page.evaluate(() =>
      (window as any).cdnCalls.filter((name: string) =>
        name.startsWith("cdn_"),
      ),
    ),
  ).toEqual([]);
  expect(
    await section.evaluate((el) => el.scrollWidth <= el.clientWidth + 1),
  ).toBe(true);
});
