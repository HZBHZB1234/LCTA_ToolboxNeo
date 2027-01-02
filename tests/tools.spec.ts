import { expect, test } from "@playwright/test";

test("工具页仅保留公告和诊断操作，旧版任务仍可查看", async ({ page }) => {
  await page.setViewportSize({ width: 880, height: 610 });
  await page.addInitScript(() => {
    const calls: unknown[] = [];
    (window as any).toolCalls = calls;
    const status = {
      version: "0.6.0",
      valid: true,
      config: { theme: "dark", configured: true },
      installed: [],
      network: [],
      history: ["extract", "repack"].map((name) => ({
        name,
        at: 1,
        message: "已完成",
        ok: true,
      })),
    };
    (window as any).__TAURI_INTERNALS__ = {
      invoke: async (cmd: string, { action, args }: any = {}) => {
        if (cmd !== "execute" || action === "ready") return null;
        if (action === "snapshot") return status;
        calls.push([action, args]);
        return {};
      },
    };
  });
  await page.goto("/");
  const button = (name: string) =>
    page.getByRole("button", { name, exact: true });
  await expect(page.getByText("提取 TextAsset")).toBeVisible();
  await button("任务中心").click();
  await expect(page.getByText("重打包 Unity 资源")).toBeVisible();
  await button("设置").click();
  await button("资源与其他工具").click();
  await expect(button("一键全优选")).toBeVisible();
  await expect(page.getByText("未测速")).toHaveCount(0);
  await expect(button("写入 hosts")).toHaveCount(0);
  const group = (name: string) =>
    page.getByRole("region", { name }).getByRole("button");
  await expect(group("公告管理")).toHaveText(["同步公告", "恢复原文"]);
  await expect(group("诊断与维护")).toHaveText([
    "检测网络",
    "打包日志",
    "生成报告",
  ]);
  await expect(
    page.getByText(/提取目录|重打包|Unity 文本提取|预下载三语原文|本地公告翻译/),
  ).toHaveCount(0);
  for (const label of ["同步公告", "恢复原文"]) {
    await button(label).click();
    await expect(page.getByRole("dialog")).toContainText("公告");
    await button("继续").click();
  }
  for (const label of ["检测网络", "打包日志", "生成报告", "打开诊断目录"])
    await button(label).click();
  await expect
    .poll(() => page.evaluate(() => (window as any).toolCalls))
    .toEqual([
      ["notice_sync", {}],
      ["notice_restore", {}],
      ["network", {}],
      ["crash_export", {}],
      ["diagnose", {}],
      ["folder", { id: "logs" }],
    ]);
});
