import { chromium } from "playwright";
import { createServer } from "node:http";
import { once } from "node:events";
import { createServer as createSocket } from "node:net";
import { spawn } from "node:child_process";
import path from "node:path";
import fs from "node:fs";
import assert from "node:assert/strict";

// Exercise the packaged WebView2 and Rust scheduler together. No installed
// providers, browser profile or game directory are reused.
const dir = path.resolve("release/verify");
fs.mkdirSync(dir, { recursive: true });
const exe = fs.realpathSync(
  path.resolve(process.argv[2] ?? "release/LCTA_ToolboxNeo.exe"),
);
const profile = fs.mkdtempSync(path.join(dir, "profile-"));
const root = path.join(profile, "LCTA_ToolboxNeo");
fs.mkdirSync(path.join(root, "database"), { recursive: true });
fs.writeFileSync(
  path.join(root, "config.json"),
  JSON.stringify({
    theme: "light",
    lang: "kr",
    game: "",
    mode: "standard",
    configured: true,
  }),
);
const records = [];
const size = 1800;
const phrase = [
  [
    "Send the report.",
    "보고서를 보내세요.",
    "報告書を送信する。",
    "发送报告。",
  ],
  [
    "The door is open.",
    "문이 열려 있습니다.",
    "扉が開いています。",
    "门开着。",
  ],
  [
    "Record the signal.",
    "신호를 기록하세요.",
    "信号を記録する。",
    "记录信号。",
  ],
  [
    "Wait for a response.",
    "응답을 기다리세요.",
    "応答を待ってください。",
    "等待回应。",
  ],
  ["Turn on the lights.", "조명을 켜세요.", "明かりをつける。", "打开灯光。"],
  [
    "Read the next page.",
    "다음 페이지를 읽으세요.",
    "次のページを読む。",
    "阅读下一页。",
  ],
  ["Check the text.", "문장을 확인하세요.", "文章を確認する。", "核对文本。"],
];
const rows = Array.from({ length: size }, (_, i) => ({
  path: "/dataList/" + i + "/text",
  group: "/dataList/=" + i,
  label: "/dataList/=" + i + "/text",
  kind: "界面",
  en: phrase[i % 7][0],
  kr: phrase[i % 7][1],
  jp: phrase[i % 7][2],
  cn: "",
  issues: [],
  method: "",
  speaker: "",
  hints: i % 7 === 0 ? { report: "报告" } : {},
}));
fs.mkdirSync(path.join(root, "translations"), { recursive: true });
const name = "UI_Local_Concurrency.json";
const draft = path.join(root, "translations", "current.json");
fs.writeFileSync(
  path.join(root, "translations", "draft-scope.json"),
  JSON.stringify({
    scope: { game: "", active: "", build: null },
    previous: null,
  }),
);
fs.writeFileSync(
  draft,
  JSON.stringify({
    file: name,
    relative: name,
    doc: { dataList: rows.map((r, i) => ({ id: i, text: r.kr })) },
    rows,
    dict: {},
  }),
);
let peak = 0,
  active = 0,
  peaks = {},
  by = {},
  seen = new Set(),
  dupes = 0;
const stub = createServer(async (req, res) => {
  let payload = "";
  for await (const chunk of req) payload += chunk;
  if (req.url !== "/v1/chat/completions" || req.method !== "POST") {
    res.writeHead(404);
    res.end();
    return;
  }
  const body = JSON.parse(payload);
  const items = JSON.parse(body.messages.at(-1).content).items;
  records.push({ model: body.model, total: items.length });
  const model = body.model;
  const pos = records.length;
  active++;
  peak = Math.max(peak, active);
  by[model] = (by[model] || 0) + 1;
  peaks[model] = Math.max(peaks[model] || 0, by[model]);
  const output = {
    items: items.map((it) => {
      if (seen.has(it.position)) dupes++;
      seen.add(it.position);
      return {
        id: it.id,
        cn: phrase.find((row) => row[0] === it.EN)?.[3] || "翻译",
      };
    }),
  };
  setTimeout(
    () => {
      by[model]--;
      active--;
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          usage: {
            prompt_tokens: 95,
            completion_tokens: 16,
            total_tokens: 111,
          },
          choices: [{ message: { content: JSON.stringify(output) } }],
        }),
      );
    },
    880 + ((pos * 181) % 1120),
  );
});
stub.listen(0, "127.0.0.1");
await once(stub, "listening");
const endpoint = "http://127.0.0.1:" + stub.address().port + "/v1";
const accounts = ["A", "B", "C"].map((id, i) => ({
  profile: {
    id,
    kind: "custom",
    name: "模拟线路 " + id,
    model: "loopback-" + id,
    endpoint,
    protocol: "openai",
    concurrency: [3, 4, 5][i],
  },
  sealed: "",
}));
fs.writeFileSync(
  path.join(root, "database/providers.json"),
  JSON.stringify({
    active: "A",
    parallel: false,
    fallback: true,
    backups: ["B", "C"],
    accounts,
  }),
);
const free = createSocket();
free.listen(0, "127.0.0.1");
await once(free, "listening");
const port = free.address().port;
free.close();

// Verify real scope binding, manual export and parallel batch translation
// against a disposable game tree. Never point the fixture at a real game.
async function verifyIncremental(page, button) {
  const game = path.join(profile, "sample-game");
  const data = path.join(game, "LimbusCompany_Data");
  const lang = path.join(data, "lang");
  const source = path.join(data, "Assets/Resources_moved/Localize/kr");
  const write = (file, value) => {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, JSON.stringify(value));
  };
  const read = (file) => JSON.parse(fs.readFileSync(file, "utf8"));
  const config = () => read(path.join(root, "config.json"));
  const activePack = () => read(path.join(lang, "config.json")).lang;
  const navigate = (title) =>
    page.locator("nav").getByText(title, { exact: true }).click();
  const confirm = () =>
    page.getByRole("dialog").getByText("继续", { exact: true }).click();
  const saved = {
    dataList: [{ id: 1, text: "已有的翻译", extra: "保留字段" }],
  };
  write(path.join(lang, "config.json"), { lang: "Original", fontSize: 24 });
  write(path.join(lang, "Original", "UI_Manual.json"), saved);
  write(path.join(lang, "Original", "Keep.json"), {
    dataList: [{ id: 4, text: "其他文件" }],
  });
  write(path.join(source, "KR_UI_Manual.json"), {
    dataList: [
      { id: 1, text: "반갑습니다." },
      { id: 2, text: "잊어버리지 마세요." },
    ],
  });
  fs.writeFileSync(path.join(game, "LimbusCompany.exe"), "");
  const before = records.length;
  await navigate("设置");
  const canvas = page.getByRole("checkbox", { name: "翻译工作台画布" });
  await canvas.uncheck();
  await page.locator("#game").fill(game);
  await page.locator("#game").press("Enter");
  await page.locator("footer").getByText("Original", { exact: true }).waitFor();
  assert.equal(config().game, game);
  assert.equal(config().translation_canvas, false);
  await navigate("翻译工作台");
  await button("扫描差异").click();
  await button("选择范围 · 1 份").click();
  await page.getByRole("checkbox", { name: /KR_UI_Manual/ }).check();
  await button("打开缺失条目").click();
  await confirm();
  await page.getByLabel("中文译稿").fill("请别忘记。");
  await button("保存并检查").click();
  await button("导出").click();
  await page.getByRole("status").filter({ hasText: /导出/ }).first().waitFor();
  await button("返回翻译工作台").click();
  await button("合并并生成完整包").click();
  await button("启用补译包").waitFor();
  const generated = read(path.join(root, "translations/generated.json"));
  const pack = path.join(root, "translations/bases", generated.id);
  const manual = read(path.join(pack, "UI_Manual.json"));
  assert.deepEqual(manual.dataList[0], saved.dataList[0]);
  assert.equal(manual.dataList[1].text, "请别忘记。");
  assert.equal(read(path.join(pack, "Keep.json")).dataList[0].text, "其他文件");
  assert.equal(activePack(), "Original");
  await button("启用补译包").click();
  await button("取消").click();
  assert.equal(activePack(), "Original");
  await button("启用补译包").click();
  await confirm();
  await button("扫描差异").waitFor();
  const first = activePack();
  assert.match(first, /^Neo_/);
  assert.deepEqual(read(path.join(lang, first, "UI_Manual.json")), manual);
  assert.deepEqual(read(path.join(lang, "Original", "UI_Manual.json")), saved);
  assert.equal(records.length, before);

  // Each file forms a separate batch. The three loopback accounts share
  // this job while the previous installation stays active until approval.
  const phrases = [
    "지도를 펼쳐 주세요.",
    "길을 알려 주세요.",
    "대답해 주세요.",
    "창문을 닫으세요.",
    "산책하러 갑시다.",
    "이제 쉬세요.",
  ];
  phrases.forEach((text, i) =>
    write(path.join(source, "KR_UI_Part" + i + ".json"), {
      dataList: [{ id: 100 + i, text }],
    }),
  );
  await navigate("设置");
  await canvas.check();
  await navigate("翻译工作台");
  await page
    .locator(".routing-workspace .incremental")
    .getByText("扫描差异")
    .click();
  await page.locator(".incremental").getByText("发现 6 处待补译").waitFor();
  await button("补译并生成汉化包").click();
  await page
    .getByRole("dialog")
    .getByText(/并行分流/)
    .waitFor();
  assert.equal(records.length, before);
  await confirm();
  await button("启用补译包").waitFor({ timeout: 30000 });
  assert.equal(activePack(), first);
  const sent = records.slice(before);
  assert.deepEqual(
    new Set(sent.map((r) => r.model)),
    new Set(accounts.map((a) => a.profile.model)),
  );
  assert.equal(
    sent.reduce((n, r) => n + r.total, 0),
    phrases.length,
  );
  const next = read(path.join(root, "translations/generated.json"));
  assert.equal(next.scope.active, first);
  assert.notEqual(next.id, generated.id);
  const nextPath = path.join(root, "translations/bases", next.id);
  assert.deepEqual(read(path.join(nextPath, "UI_Manual.json")), manual);
  for (let i = 0; i < phrases.length; i++) {
    const result = read(path.join(nextPath, "UI_Part" + i + ".json"));
    assert.deepEqual(result.dataList[0], { id: 100 + i, text: "翻译" });
  }
  await navigate("设置");
  await canvas.uncheck();
  await navigate("翻译工作台");
  await button("启用补译包").click();
  await confirm();
  await button("扫描差异").click();
  await page.getByText("未发现待补译内容", { exact: true }).waitFor();
  assert.notEqual(activePack(), first);
  assert.equal(config().auto_update, false);
  assert.equal(read(path.join(lang, "config.json")).fontSize, 24);
  assert.deepEqual(read(path.join(lang, "Original", "UI_Manual.json")), saved);
  console.log("incremental verified", {
    manual: 1,
    parallel: sent.length,
    models: new Set(sent.map((r) => r.model)).size,
    remaining: 0,
  });
}

const child = spawn(exe, [], {
  cwd: dir,
  windowsHide: true,
  env: {
    ...process.env,
    APPDATA: profile,
    HTTPS_PROXY: "http://127.0.0.1:1",
    NO_PROXY: "localhost,127.0.0.1",
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:
      "--remote-debugging-address=127.0.0.1 --remote-debugging-port=" + port,
  },
});
const gone = once(child, "exit");
console.log({ pid: child.pid, port, profile });
const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
let browser, page;
const capture = async (name) => {
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({
    path: path.join(dir, "native-" + name + ".png"),
    animations: "disabled",
  });
};
try {
  for (let i = 0; i < 90; i++) {
    await delay(200);
    if (child.exitCode != null) throw new Error("early exit " + child.exitCode);
    try {
      const targets = await (
        await fetch("http://127.0.0.1:" + port + "/json/list")
      ).json();
      if (!targets.some((t) => t.url.includes("tauri.localhost"))) continue;
      browser = await chromium.connectOverCDP("http://127.0.0.1:" + port);
      break;
    } catch (e) {
      if (i === 89) console.log(e.message);
    }
  }
  assert(browser, "WebView not ready");
  page = browser
    .contexts()[0]
    .pages()
    .find((p) => p.url().includes("tauri.localhost"));
  if (!page)
    page = await browser.contexts()[0].waitForEvent("page", { timeout: 5000 });
  page.setDefaultTimeout(8500);
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  await page.locator(".dashboard").waitFor();
  const button = (name) => page.getByRole("button", { name, exact: true });
  await page.locator("nav").getByText("翻译工作台").click();
  await page.locator(".simple-desk").waitFor();
  assert.equal(await page.locator(".network-field").count(), 0);
  await capture("simple");
  await page.locator("nav").getByText("设置", { exact: true }).click();
  const canvas = page.getByRole("checkbox", { name: "翻译工作台画布" });
  assert.equal(await canvas.isChecked(), false);
  await canvas.check();
  await page.locator("nav").getByText("翻译工作台").click();
  await page.locator(".network-field").waitFor();
  assert.equal(await page.locator("nav button svg:visible").count(), 7);
  await button("切换为竖向导航").click();
  await page.locator(".shell.vertical").waitFor();
  await button("并发回放").click();
  await page.locator(".packet-preview").nth(2).waitFor();
  await capture("playback");
  assert.equal(
    JSON.parse(fs.readFileSync(path.join(root, "config.json"), "utf8"))
      .translation_canvas,
    true,
  );
  await button("退出回放").click();
  assert.equal(records.length, 0);
  assert.equal(
    JSON.parse(fs.readFileSync(draft)).rows.filter((r) => r.cn).length,
    0,
  );
  await button("切换为横向导航").click();
  await page.locator(".shell:not(.vertical)").waitFor();
  await button("继续上次工作").click();
  await button(name).waitFor();
  await button("画布接线").click();
  const laneC = page.locator('[data-account="C"]'),
    core = page.locator('[data-node="hub"]');
  await core.dragTo(laneC);
  assert.equal(await laneC.getAttribute("aria-pressed"), "false");
  assert.equal(await page.locator(".wire").count(), 2);
  await laneC.dragTo(core);
  assert.equal(await laneC.getAttribute("aria-pressed"), "true");
  await button("并行分流").click();
  await capture("wiring");
  await button("应用接线").click();
  await page.waitForFunction(
    () => document.querySelectorAll(".worker.inUse").length === 3,
  );
  assert.equal(records.length, 0);
  await button("配置路由").click();
  await button("并行分流").click();
  await button("配置 模拟线路 C").click();
  await capture("route-dialog");
  await button("保存线路").click();
  await page.waitForFunction(
    () => document.querySelectorAll(".worker.inUse").length === 3,
  );
  assert.equal(
    JSON.parse(fs.readFileSync(path.join(root, "database/providers.json")))
      .parallel,
    true,
  );
  await page.waitForTimeout(350);
  await capture("parallel-ready");
  await assert.doesNotReject(async () => {
    const kr = page.locator('[data-node="kr"]');
    const origin = await kr.boundingBox();
    await page.mouse.move(origin.x + 30, origin.y + 20);
    await page.mouse.down();
    await page.mouse.move(origin.x + 72, origin.y + 38, { steps: 10 });
    await page.mouse.up();
    assert.equal(Math.round((await kr.boundingBox()).x - origin.x), 42);
    await button("自动排列").click();
    await page.waitForTimeout(275);
    assert.equal(Math.round((await kr.boundingBox()).x - origin.x), 0);
  });
  await button("模型翻译").click();
  await page
    .getByRole("dialog")
    .getByText("并行分流", { exact: false })
    .waitFor();
  await capture("consent");
  await page.getByRole("dialog").getByText("继续", { exact: true }).click();
  await page.waitForFunction(
    () => document.querySelectorAll(".worker .transmitting").length === 3,
  );
  await page.locator(".packet-preview").nth(2).waitFor();
  await page.waitForFunction(
    () =>
      document.querySelectorAll(".response text").length >= 2 ||
      matchMedia("(prefers-reduced-motion:reduce)").matches,
  );
  await page.waitForTimeout(220);
  await page.screenshot({ path: path.join(dir, "native-parallel.png") });
  await button("并发监视器").click();
  await page.locator(".monitor .entry").first().waitFor();
  await page.waitForTimeout(320);
  await page.screenshot({ path: path.join(dir, "native-monitor.png") });
  await button("只看 模拟线路 A 的回传").click();
  await button("暂停刷新").click();
  const paused = await page.locator(".entry").allTextContents();
  assert(!!paused.length && paused.every((row) => row.includes("模拟线路 A")));
  await page.waitForTimeout(600);
  assert.deepEqual(await page.locator(".entry").allTextContents(), paused);
  await button("恢复刷新").click();
  await button("关闭监视器").click();
  await page
    .locator(".feedline")
    .getByText(/翻译完成/)
    .waitFor({ timeout: 30000 });
  await capture("parallel-done");
  const result = JSON.parse(fs.readFileSync(draft, "utf8"));
  assert.equal(result.rows.filter((r) => r.issues.length).length, 0);
  assert.equal(seen.size, size);
  assert.equal(dupes, 0);
  assert.equal(peak, 12);
  assert.deepEqual(peaks, {
    "loopback-A": 3,
    "loopback-B": 4,
    "loopback-C": 5,
  });
  assert(result.rows.every((r, i) => r.cn === phrase[i % 7][3]));
  await button("并发监视器").click();
  await page.waitForFunction(
    () => document.querySelectorAll(".entry").length === 32,
  );
  const readout = await page.locator(".monitor .readout b").allTextContents();
  assert.deepEqual(
    readout.map((t) => Number(t.replace(/,/g, ""))),
    [0, records.length, records.length, size, records.length * 111],
  );
  await button("关闭监视器").click();
  await button("导出译文").click();
  await page
    .locator(".feedline")
    .getByText(/译稿已导出/)
    .waitFor();
  const out = JSON.parse(
    fs.readFileSync(path.join(root, "translations/output", name), "utf8"),
  );
  assert(
    out.dataList.every((it, i) => it.id === i && it.text === phrase[i % 7][3]),
  );
  // Re-translate a single row, cancel while it is in flight and check that
  // the already exported project stays usable and no follow-up was sent.
  await button("校对译稿").click();
  await button("重译本条").click();
  const completedRequests = records.length;
  await page.getByRole("dialog").getByText("继续", { exact: true }).click();
  await page.locator(".task-progress").waitFor();
  assert.equal(records.length, completedRequests + 1);
  await button("取消").click();
  await page.locator(".task-progress").waitFor({ state: "hidden" });
  await page.locator(".status.error").filter({ hasText: "已取消" }).waitFor();
  await page.waitForTimeout(500);
  assert.equal(records.length, completedRequests + 1);
  assert.deepEqual(
    JSON.parse(fs.readFileSync(path.join(root, "translations/output", name))),
    out,
  );
  assert.deepEqual(errors, []);
  console.log("verified", {
    peak,
    peaks,
    total: size,
    batches: completedRequests,
    cancelled: 1,
  });
  await verifyIncremental(page, button);
  assert.deepEqual(errors, []);
  await button("关闭窗口").click();
  await Promise.race([gone, delay(4800)]);
  assert.equal(child.exitCode, 0);
} catch (e) {
  if (page && !page.isClosed()) {
    console.error(
      (await page.locator("body").innerText({ timeout: 1000 })).slice(0, 1450),
    );
    await capture("problem").catch(() => {});
  }
  throw e;
} finally {
  await browser?.close().catch(() => {});
  if (child.exitCode === null) child.kill();
  stub.close();
  await Promise.race([gone, delay(3500)]);
  // Only remove the unique test profile created by this invocation.
  const resolved = fs.realpathSync(profile);
  if (
    path.dirname(resolved) === fs.realpathSync(dir) &&
    /^profile-[A-Za-z0-9]{6}$/.test(path.basename(resolved))
  ) {
    try {
      await fs.promises.rm(resolved, {
        recursive: true,
        force: true,
        maxRetries: 8,
        retryDelay: 220,
      });
    } catch (e) {
      console.warn("WebView2 still holds this test profile", e.message);
    }
  }
}
