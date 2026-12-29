<script setup lang="ts">
import {
  ref,
  shallowRef,
  computed,
  watch,
  onMounted,
  onBeforeUnmount,
  nextTick,
} from "vue";
import {
  Home,
  Menu,
  Cpu,
  Database,
  ChevronLeft,
  HardDrive,
  ArrowDownLeft,
  Info,
  Settings2,
  Package,
  Languages,
  Play,
  SlidersHorizontal,
  Wrench,
  Search,
  ArrowUpRight,
  ArrowRight,
  Settings,
  History,
  FolderOpen,
  Check,
  CircleAlert,
  Sun,
  Moon,
  RefreshCcw,
  RotateCcw,
  X,
  LoaderCircle,
  Activity,
  Download,
  Box,
  BookOpen,
  ShieldCheck,
} from "lucide-vue-next";
import {
  request,
  current,
  defaultStyle,
  dropped,
  type Stats,
  type Traffic,
  task,
  titles,
  type Action,
  type Project,
  type Status,
  type Config,
} from "./bridge";
import Dashboard from "./Dashboard.vue";
import Tasks from "./Tasks.vue";
import Brand from "./Brand.vue";
import TitleBar from "./TitleBar.vue";
import Modal from "./Modal.vue";
import Packages from "./Packages.vue";
import Enhance from "./Enhance.vue";
import LaunchSettings from "./LaunchSettings.vue";
import { usePreferences } from "./preferences";
import { appWindow, useNavLayout } from "./window";
import { modalOpen } from "./layers";
import loadingLicense from "../src-tauri/resources/llc/LICENSE?raw";
import "./window.css";
import { PanelLeft, PanelTop } from "lucide-vue-next";
import Overlay from "./Overlay.vue";
import { createSession, type Patch } from "./studio/session";
import { useDesktop, useIndicator, depart, reduced } from "./motion";
import Workbench from "./Workbench.vue";
import Providers from "./Providers.vue";
import logosLicense from "./assets/providers/LobeHub-LICENSE.txt?raw";
import fontLicense from "./assets/Google-Sans-Flex-LICENSE.txt?raw";
const settingsAreas = [
  ["general", "通用", Settings2],
  ["services", "模型服务", Cpu],
  ["translation", "翻译偏好", Languages],
  ["storage", "存储管理", HardDrive],
  ["about", "关于", Info],
] as const;
const nav = [
  ["首页", Home],
  ["汉化管理", Package],
  ["翻译工作台", Languages],
  ["文本增强", SlidersHorizontal],
  ["启动器", Play],
  ["工具", Wrench],
  ["任务中心", History],
  ["设置", Settings],
] as const;
const page = ref(0),
  s = shallowRef<Status>(),
  form = ref<Config>(),
  studio = createSession(),
  managing = ref(false),
  search = ref(""),
  searchEl = ref<HTMLInputElement>();
const busy = ref<Action>(),
  stage = ref(""),
  percent = ref(0),
  dialog = ref(""),
  note = ref(""),
  error = ref(false),
  dark = ref(false),
  pending = ref<() => void>();
const stats = ref<Stats>();
const sources = [
  ["au", "LCTAAU", "推荐 · 完整预翻译包"],
  ["llc", "零协会", "官方发布的中文文本"],
  ["ourplay", "OurPlay", "手机端 · 标准版"],
  ["fun", "OurPlay 趣味", "手机端 · 趣味版"],
  ["local", "本地包", "离线导入与安装"],
];
const sourceName = computed(
  () => sources.find((v) => v[0] === s.value?.config.source)?.[1] ?? "LCTAAU",
);
const tools = [
  [
    "crash_export",
    History,
    "打包游戏日志",
    "将 Player 日志和启动诊断写入本地 ZIP，不上传。",
  ],
  [
    "repack",
    Box,
    "重打包 Unity 资源",
    "选取修改后的提取文件夹。原件保留，输出到 repacked。",
  ],
  [
    "notice_sync",
    RefreshCcw,
    "同步公告汉化",
    "只更新游戏已缓存的公告正文和标题，自动备份原文。",
  ],
  [
    "notice_restore",
    RotateCcw,
    "还原公告",
    "还原由 Neo 管理的公告，跳过后续已变动的文件。",
  ],
  ["network", Activity, "网络诊断", "测量资源、公告和 GitHub 端点的响应时间。"],
  [
    "preload",
    Download,
    "预下载三语原文",
    "按当前游戏版本下载韩文、英文和日文文本到本地缓存。",
  ],
  [
    "extract",
    Box,
    "Unity 文本提取",
    "选择可信的 UnityFS 或 .assets 文件，提取 TextAsset。",
  ],
  [
    "open",
    BookOpen,
    "本地公告翻译",
    "选择已下载的公告 JSON，在工作台处理文本。",
  ],
  [
    "diagnose",
    ShieldCheck,
    "生成诊断报告",
    "检查游戏、语言包和数据目录，不包含 API 密钥。",
  ],
] as const;
const found = computed(() =>
  [
    ...nav.map(([n], i) => ({ n, run: () => go(i) })),
    ...tools.map(([a, , n]) => ({ n, run: () => act(a, { id: "notice" }) })),
    { n: "模型服务 · 供应商", run: serviceSettings },
    { n: "打开原文", run: () => act("open") },
    { n: "试用技能示例", run: () => act("demo") },
    { n: "输出目录", run: () => act("folder", { id: "output" }) },
    { n: "启动游戏", run: () => act("launch") },
    { n: "获取汉化", run: () => go(1) },
    { n: "导入本地语言包", run: () => act("import") },
  ].filter((t) =>
    t.n.toLowerCase().includes(search.value.trim().toLowerCase()),
  ),
);
const confirm: Partial<Record<Action, string>> = {
  bundles:
    "将按当前官方清单补齐所有缺失 Bundle，写入游戏的 Unity 缓存。可能消耗大量流量和磁盘空间。请先退出游戏。",
  prepare_now: "按当前游戏版本补齐资源和三语原文，可能消耗大量流量和磁盘空间。",
  repack: "请只选择来自可信游戏资源、包含 neo-assets.json 的提取文件夹。",
  clear_cache:
    "将移除下载缓存、未完成的断点、三语预下载和已提取的 Unity 文件（包括编辑过的副本）。汉化库、译稿和备份都会保留。",
  batch:
    "将替换当前工作台草稿。批量翻译会把所选文件的缺失文本和必要上下文发给模型，可能产生费用。通过检查的文件会保存到输出目录。",
  steam:
    "请先退出 Steam。将备份最近使用账号的原启动选项，并写入当前 Neo 命令。",
  steam_restore: "请先退出 Steam。将恢复 Neo 写入前的启动选项。",
  notice_sync: "从 notice.lcta.top 下载并应用已缓存公告的中文译文。",
  notice_restore: "将还原由 Neo 写入的本地公告。",
  demo: "打开示例将替换当前工作台的草稿。已导出文件和已保存的翻译记忆不受影响。",
  install:
    "将启用已生成的补译包并暂停自动更新汉化。原语言包会保留，可以随时切回。",
  change: "将备份原配置并切换语言包，同时暂停自动更新汉化。",
  remove: "备份后卸载所选 Neo 语言包。",
  restore: "将游戏语言设置恢复至上一次操作前。",
  translate:
    "会向设置中的模型服务发送选中文本、相关上下文及命中术语，可能产生费用。",
  launch: "将按启动器配置准备资源并运行游戏。",
  fetch: "下载后自动校验、安装并启用。原语言包和配置备份会保留。",
  import: "导入本地语言包并启用，暂停自动更新汉化。",
  mobile: "选择手机端 ZIP，转换后启用并暂停自动更新汉化。",
  setup:
    "将下载并启用 LCTAAU 完整预翻译包，沿用已选字体。不会修改 Steam 启动项，可以在首页撤销。",
  undo_setup: "将恢复之前的游戏语言和汉化来源，保留下载的包。",
  migrate:
    "选择目标目录后会复制并校验游戏 Unity 缓存。验证通过后通过目录联接切换位置并释放原盘空间，请先退出游戏。",
  return_cache:
    "退出游戏并确保原盘空间充足。将迁移后的最新缓存复制回原处并清理目标副本。",
};

const { project, drafts } = studio;
useIndicator(page);
const { vertical, toggleLayout } = useNavLayout();
const navOpen = ref(false),
  viewport = ref<HTMLElement>(),
  searchIndex = ref(0);
const bootError = ref(""),
  dialogTitle = ref(""),
  closing = ref(false),
  refreshing = ref(false);
const statusVisible = ref(false),
  cancelling = ref(false);
const mode = matchMedia("(prefers-color-scheme: dark)");
const overviewVisible = computed(
  () => page.value === 2 && studio.state.view === "network",
);
const inlineProgress = computed(() => {
  const job = studio.activity.value;
  return (
    overviewVisible.value &&
    job?.running &&
    (form.value?.translation_canvas ||
      ["translate", "batch", "rules"].includes(job.action))
  );
});
const studioOpen = computed(
  () => page.value === 2 && !!project.value && !overviewVisible.value,
);
const routed = new Set<Action>([
  "translate",
  "batch",
  "rules",
  "demo",
  "project",
  "open",
  "previous",
  "export",
]);
function startActivity(action: Action, args: Record<string, unknown>) {
  if (!routed.has(action) && !(action === "drop" && args.original)) return;
  const online = action === "translate" || (action === "batch" && args.online);
  const account = online
    ? s.value?.services?.accounts.find(
        (a) => a.id === s.value?.services?.active,
      )
    : undefined;
  studio.activity.value = {
    action,
    started: Date.now(),
    running: true,
    stage: titles[action],
    percent: 0,
    account: account?.name,
    model: account?.model,
    kind: account?.kind,
  };
}
function endActivity(action: Action, traffic?: Traffic, failure?: string) {
  const current = studio.activity.value;
  if (!current?.running || current.action !== action) return;
  const title =
    action === "demo"
      ? "示例已载入"
      : action === "export"
        ? "译稿已导出"
        : action === "rules"
          ? "离线处理完成"
          : action === "translate"
            ? "翻译完成"
            : action === "batch"
              ? "批量任务完成"
              : "原文已对齐";
  studio.activity.value = {
    ...current,
    ended: Date.now(),
    running: false,
    failed: !!failure,
    stage: failure || title,
    percent: failure ? current.percent : 100,
    traffic: traffic ?? current.traffic,
  };
}
function chooseMode(mode: string) {
  if (locked.value || !s.value || !form.value) return;
  studio.state.offline = mode === "offline";
  if (mode !== "offline" && form.value.mode !== mode) {
    form.value.mode = mode;
    void flush();
  }
}
const changesInstallation = new Set<Action>([
  "change",
  "restore",
  "install",
  "setup",
  "undo_setup",
  "fetch",
  "mobile",
  "import",
  "remove",
]);
const changingDraft = new Set<Action>([
  ...changesInstallation,
  "batch",
  "previous",
  "project",
  "demo",
  "open",
  "rules",
  "translate",
  "apply_update",
  "drop",
]);
const cancellable = new Set<Action>([
  "bundles",
  "bundle_scan",
  "repack",
  "prepare_now",
  "fetch",
  "setup",
  "migrate",
  "return_cache",
  "enhance",
  "generate",
  "mobile",
  "translate",
  "notice_sync",
  "batch",
  "scan",
  "preload",
  "network",
  "import",
  "install",
  "drop",
  "rules",
]);
let lastDrop = "",
  hide = 0,
  progressDelay = 0,
  poll = 0,
  job = 0,
  checkDrop = false;
let afterSave: (() => void) | undefined;
const timeFormat = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit",
  day: "2-digit",
  hour: "2-digit",
  minute: "2-digit",
});
function time(at: number) {
  return timeFormat.format(at * 1000);
}
function toast(msg: string, bad = false) {
  error.value = bad;
  note.value = msg;
  clearTimeout(hide);
  hide = window.setTimeout(() => (note.value = ""), bad ? 8500 : 2900);
}
function providerLock(value: boolean) {
  if (value) busy.value = "provider";
  else if (busy.value === "provider") busy.value = undefined;
}
let navigation = 0;
function go(i: number) {
  if (busy.value === "provider") return;
  dialog.value = "";
  navOpen.value = false;
  navigation++;
  page.value = i;
  viewport.value?.scrollTo(0, 0);
}
function jump(id: string) {
  nextTick(() => {
    const section = document.getElementById(id);
    section?.scrollIntoView({ block: "start" });
    section?.focus({ preventScroll: true });
  });
}
function serviceSettings() {
  go(7);
  jump("services");
}
function gameSettings() {
  go(7);
  nextTick(() => document.querySelector<HTMLInputElement>("#game")?.focus());
}
let themeFrame = 0;
let swapped: Animation | undefined;
function theme(v: string) {
  dark.value = v === "dark" || (v === "system" && mode.matches);
  const root = document.documentElement;
  const next = dark.value ? "dark" : "light";
  if (root.dataset.mode === next) return;
  // Change the palette in one frame. Independent hover transitions would
  // otherwise leave pale text over the light surface for a few frames.
  root.classList.add("retint");
  root.dataset.mode = next;
  cancelAnimationFrame(themeFrame);
  themeFrame = requestAnimationFrame(() => {
    themeFrame = requestAnimationFrame(() => root.classList.remove("retint"));
  });
  swapped?.cancel();
  if (viewport.value && !reduced()) {
    swapped = document
      .getElementById("app")
      ?.animate([{ opacity: 0.8 }, { opacity: 1 }], {
        duration: 180,
        easing: "ease-out",
      });
  }
}
function syncTheme() {
  if (form.value) theme(form.value.theme);
}
async function refresh(fonts = false) {
  const result = await request<Status>("snapshot", {
    fonts: fonts || !s.value,
  });
  result.fonts ??= s.value?.fonts ?? [];
  result.config = {
    ...result.config,
    style: { ...defaultStyle(), ...result.config.style },
  };
  s.value = result;
  if (!form.value) {
    form.value = { ...result.config, style: { ...result.config.style } };
    syncTheme();
  }
}
const { flush, settle, applying, switchingGame, failure, writing, dirty } =
  usePreferences(
    form,
    s,
    busy,
    refresh,
    studio.reset,
    () => !!drafts.size,
    toast,
  );
const locked = computed(
  () =>
    !!busy.value || refreshing.value || applying.value || switchingGame.value,
);
const updateVersion = ref("");
const updateError = ref("");
const showUpdate = computed(
  () =>
    !!updateVersion.value &&
    !drafts.size &&
    !managing.value &&
    !applying.value &&
    !dialog.value &&
    !closing.value &&
    (!busy.value ||
      busy.value === "apply_update" ||
      busy.value === "skip_update"),
);
async function chooseUpdate(action: "skip_update" | "apply_update") {
  if (busy.value || !updateVersion.value) return;
  updateError.value = "";
  busy.value = action;
  try {
    if (action === "apply_update" && !(await settle())) {
      updateError.value = "请先检查并保存设置，再安装更新。";
      return;
    }
    await request(action, { id: updateVersion.value });
    updateVersion.value = "";
  } catch (e) {
    updateError.value = String(e);
  } finally {
    busy.value = undefined;
  }
}
async function reload() {
  if (locked.value) return;
  refreshing.value = true;
  try {
    if (!(await flush())) return;
    await refresh(true);
    toast("已刷新本地状态");
  } catch (e) {
    toast(String(e), true);
  } finally {
    refreshing.value = false;
  }
}
function confirmDraft(continueWith: () => void) {
  afterSave = continueWith;
  dialogTitle.value = "保留未保存的译稿";
  dialog.value =
    "有 " +
    drafts.size +
    " 条译稿尚未保存。保存后会进行结构检查，有问题的条目仍会保留在本地草稿中。";
  pending.value = continueWith;
}
async function saveBefore() {
  const run = afterSave;
  dialog.value = "";
  if (await review()) run?.();
}
function nextStep() {
  const run = pending.value;
  dialog.value = "";
  run?.();
}
async function review(index?: number) {
  if (locked.value || !project.value) return false;
  busy.value = "review";
  try {
    if (!(await flush())) return false;
    const result = await request<Patch>("review", studio.edits(index));
    studio.apply(result);
    if (s.value) s.value = { ...s.value, memory: result.memory };
    const invalid = result.changes.filter(
      (change) => change.issues.length,
    ).length;
    if (index === undefined)
      toast(
        "已保存 " +
          result.changes.length +
          " 条修订" +
          (invalid ? "，" + invalid + " 条待复核" : ""),
      );
    return true;
  } catch (e) {
    toast(String(e), true);
    return false;
  } finally {
    busy.value = undefined;
  }
}
function trackProgress(action: Action) {
  const id = ++job;
  cancelling.value = false;
  stage.value = titles[action];
  stats.value = undefined;
  percent.value = 0;
  statusVisible.value = false;
  async function read() {
    if (id !== job) return;
    try {
      const p = await task();
      if (id !== job || !p) return;
      cancelling.value ||= p.cancel;
      stage.value = cancelling.value ? "正在取消…" : p.stage || titles[action];
      stats.value = p.stats;
      percent.value = p.percent;
      const current = studio.activity.value;
      if (current?.running && current.action === action) {
        studio.activity.value = {
          ...current,
          percent: p.percent,
          stage: stage.value,
          stats: p.stats,
          traffic: p.traffic,
        };
      }
    } catch {
    } finally {
      if (id === job)
        poll = window.setTimeout(
          read,
          document.hidden ? 1200 : inlineProgress.value ? 170 : 350,
        );
    }
  }
  progressDelay = window.setTimeout(
    () => {
      if (id !== job) return;
      statusVisible.value = true;
      if (cancellable.has(action)) read();
    },
    studio.activity.value?.running ? 105 : 220,
  );
}
async function cancel() {
  cancelling.value = true;
  try {
    await task(true);
  } catch (e) {
    cancelling.value = false;
    toast(String(e), true);
  }
}
async function act(
  action: Action,
  args: Record<string, unknown> = {},
  yes = false,
  discard = false,
) {
  if (locked.value) return toast("请等待当前操作结束", true);
  const id = String(args.id || "");
  if (
    !yes &&
    !discard &&
    drafts.size &&
    changingDraft.has(action) &&
    (action !== "drop" || args.original || args.changesInstallation)
  ) {
    confirmDraft(() => act(action, args, false, true));
    return;
  }
  afterSave = undefined;
  if (
    (action === "translate" || (action === "batch" && args.online)) &&
    (!s.value?.config.model || !s.value?.services?.active)
  ) {
    serviceSettings();
    toast("请先添加供应商并选择模型", true);
    return;
  }
  if (!yes && confirm[action] && (action !== "demo" || s.value?.project)) {
    const selected = s.value?.services?.accounts.find(
      (v) => v.id === s.value?.services?.active,
    );
    const service = s.value?.services;
    const backups = service?.fallback
      ? service.backups
          ?.filter((id) => id !== selected?.id)
          .map((id) => service.accounts.find((p) => p.id === id))
          .map((p) => p?.name + " / " + p?.model)
      : [];
    const target =
      [selected?.name, selected?.model].filter(Boolean).join(" / ") +
      (backups?.length
        ? service?.parallel
          ? " 与 " +
            backups.join("、") +
            "（并行分流，各账号接收不同批次，故障时可能转交其他已选账号）"
          : "（故障时依次转交 " + backups.join(" → ") + "）"
        : "");
    pending.value = () => act(action, args, true);
    dialogTitle.value = titles[action];
    dialog.value =
      (action === "change" || action === "remove"
        ? String(args.label || id) + " · " + confirm[action]
        : action === "batch"
          ? args.online
            ? "将翻译" +
              (args.id === "full"
                ? "全部游戏原文"
                : args.id === "directory"
                  ? "所选目录中的游戏文本"
                  : args.id === "resume"
                    ? "上次未完成的任务"
                    : "选中的缺失和变更条目") +
              "。将向 " +
              target +
              " 发送原文、相关上下文和术语，可能产生费用。校验通过后导出，增量任务将生成完整汉化包。"
            : "打开所选条目并保留上一份草稿。"
          : action === "translate"
            ? "将向 " +
              target +
              " 发送" +
              (args.index != null
                ? "第 " + (Number(args.index) + 1) + " 条原文"
                : "需要翻译的原文") +
              "、术语和上下文，可能产生费用。"
            : action === "fetch"
              ? String(args.label || sourceName.value) + " · " + confirm[action]
              : confirm[action]) +
      (args.files ? " 文件数 " + (args.files as string[]).length : "");
    return;
  }

  dialog.value = "";
  busy.value = action;
  const originalPage = navigation;
  const previous = studio.activity.value;
  if (routed.has(action)) note.value = "";
  try {
    if (action !== "choose" && !(await flush())) return;
    startActivity(action, args);
    trackProgress(action);
    const r = await request<{
      path?: string;
      message?: string;
      file?: string;
      traffic?: Traffic;
    }>(action, args);
    endActivity(action, r?.traffic);
    if (action === "choose" && r?.path && form.value) {
      form.value.game = r.path;
      await flush();
      return;
    }
    const switched =
      changesInstallation.has(action) ||
      (action === "drop" && args.changesInstallation);
    if (switched) studio.reset();
    if (r?.file && Array.isArray((r as Project).rows)) {
      studio.open(r as Project, action === "rules" || action === "translate");
      if (
        !form.value?.translation_canvas &&
        !(r as Project).batchResult &&
        (r as Project).rows.length &&
        !["translate", "rules"].includes(action)
      )
        studio.state.view = "editor";
      if (
        navigation === originalPage &&
        page.value !== 2 &&
        !dialog.value &&
        !managing.value
      )
        go(2);
      else if (page.value !== 2)
        toast(studio.activity.value?.stage || "译稿已更新");
    } else if (
      action === "scan" &&
      navigation === originalPage &&
      page.value !== 2 &&
      !dialog.value &&
      !managing.value
    )
      go(2);
    if (r?.message) toast(r.message);
    if (!["project", "folder", "choose"].includes(action)) {
      await refresh();
      if (s.value && form.value && switched) {
        const now = s.value.config;
        Object.assign(form.value, {
          game: now.game,
          source: now.source,
          auto_update: now.auto_update,
          configured: now.configured,
        });
      }
    }
  } catch (e) {
    if (String(e).includes("已取消选择")) studio.activity.value = previous;
    else endActivity(action, undefined, String(e));
    if (
      ["translate", "batch", "rules"].includes(action) &&
      !drafts.size &&
      !String(e).includes("已取消选择")
    ) {
      try {
        const result = await request<Project>("project");
        if (result?.file) studio.open(result, true);
      } catch {}
    }
    if (!String(e).includes("已取消选择")) toast(String(e), true);
    await refresh().catch(() => {});
  } finally {
    job++;
    clearTimeout(progressDelay);
    clearTimeout(poll);
    statusVisible.value = false;
    busy.value = undefined;
  }
}
function toggleTheme() {
  if (!s.value || !form.value || busy.value || refreshing.value) return;
  const target = dark.value ? "light" : "dark";
  form.value.theme = target;
}
function command() {
  if (
    dialog.value ||
    managing.value ||
    !form.value?.command_palette ||
    showUpdate.value
  )
    return;
  navOpen.value = false;
  dialog.value = "search";
  search.value = "";
  searchIndex.value = 0;
  nextTick(() => searchEl.value?.focus());
}
function chooseResult(i: number) {
  const result = found.value[i];
  if (!result) return;
  dialog.value = "";
  result.run();
}
function stepResult(step: number) {
  const n = found.value.length;
  if (!n) return;
  searchIndex.value = (searchIndex.value + step + n) % n;
  nextTick(() =>
    document
      .getElementById("result-" + searchIndex.value)
      ?.scrollIntoView({ block: "nearest" }),
  );
}
function hot(e: KeyboardEvent) {
  if (
    e.defaultPrevented ||
    managing.value ||
    e.isComposing ||
    dialog.value ||
    document.querySelector("dialog[open]")
  )
    return;
  if (form.value?.command_palette && e.ctrlKey && e.key.toLowerCase() === "k") {
    e.preventDefault();
    command();
  }
  if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "b") {
    e.preventDefault();
    toggleLayout();
  }
  if (e.key === "Escape") navOpen.value = false;
  if (
    e.ctrlKey &&
    e.key.toLowerCase() === "s" &&
    [7, 4, 3].includes(page.value)
  ) {
    e.preventDefault();
    void flush();
  }
}
function copy() {
  navigator.clipboard.writeText(s.value!.steam).then(
    () => toast("已复制 Steam 启动项"),
    () => toast("请手动选中启动项复制", true),
  );
}
async function receiveDrop() {
  checkDrop = true;
  if (
    showUpdate.value ||
    closing.value ||
    managing.value ||
    dialog.value ||
    locked.value ||
    !s.value ||
    document.querySelector("dialog[open]")
  )
    return;
  checkDrop = false;
  try {
    const v = await dropped();
    if (!v?.token || lastDrop === v.token) return;
    if (
      managing.value ||
      showUpdate.value ||
      dialog.value ||
      locked.value ||
      closing.value ||
      document.querySelector("dialog[open]")
    ) {
      checkDrop = true;
      return;
    }
    lastDrop = v.token;
    if (v.kind === "不支持的格式")
      return toast("支持游戏目录、汉化包、原文 JSON 和字体", true);
    afterSave = undefined;
    const changesInstallation =
      v.kind === "游戏目录" || v.kind.includes("汉化");
    pending.value = () =>
      act("drop", {
        token: v.token,
        original: v.kind === "打开翻译原文",
        changesInstallation,
      });
    dialogTitle.value = v.kind;
    dialog.value =
      v.path +
      (v.kind.includes("汉化")
        ? "\n将导入并启用该语言包，暂停自动更新汉化。"
        : "");
  } catch (e) {
    toast(String(e), true);
  }
}
async function leave() {
  if (closing.value) return;
  closing.value = true;
  if (!(await settle())) {
    closing.value = false;
    return;
  }
  const animation = await depart(document.getElementById("app"));
  try {
    await appWindow?.destroy();
  } catch (e) {
    animation?.cancel();
    closing.value = false;
    toast(String(e), true);
  }
}
function requestClose() {
  if (closing.value) return;
  if (busy.value || refreshing.value)
    return toast("当前操作尚未结束，请等待完成或先取消任务", true);
  if (!showUpdate.value && document.querySelector("dialog[open]")) {
    if (dialog.value) dialog.value = "";
    else
      document
        .querySelector("dialog[open]")
        ?.dispatchEvent(new Event("cancel", { cancelable: true }));
    return;
  }
  if (drafts.size) return confirmDraft(() => finishClose());
  finishClose();
}
function finishClose() {
  afterSave = undefined;
  leave();
}
useDesktop(receiveDrop, requestClose, toast);
async function boot() {
  bootError.value = "";
  try {
    await refresh(true);
    await nextTick();
    if (checkDrop) void receiveDrop();
    const result = await request<{ updateVersion?: string } | null>("ready");
    updateVersion.value = result?.updateVersion ?? "";
  } catch (e) {
    bootError.value = String(e);
    if (s.value) toast(String(e), true);
  }
}
onMounted(() => {
  boot();
  window.addEventListener("keydown", hot);
  mode.addEventListener("change", syncTheme);
});
onBeforeUnmount(() => {
  job++;
  cancelAnimationFrame(themeFrame);
  clearTimeout(progressDelay);
  clearTimeout(poll);
  clearTimeout(hide);
  window.removeEventListener("keydown", hot);
  mode.removeEventListener("change", syncTheme);
});
watch(() => form.value?.theme, syncTheme);
watch(search, () => (searchIndex.value = 0));
watch([locked, dialog, managing, showUpdate, modalOpen], () => {
  if (checkDrop) nextTick(receiveDrop);
});
</script>
<template>
  <div
    class="shell"
    :class="{
      vertical,
      working: studioOpen,
      focused: studioOpen && studio.state.focus,
    }"
  >
    <TitleBar class="top" @close="requestClose" @error="toast($event, true)">
      <div class="top-inner" :inert="modalOpen || closing">
        <button
          class="menu-btn text"
          aria-label="页面导航"
          :aria-expanded="navOpen"
          @click="navOpen = !navOpen"
        >
          <Menu />
        </button>
        <div class="wordmark"><Brand /></div>
        <nav
          ref="track"
          :aria-label="vertical ? '主导航 · 纵向' : '主导航 · 横向'"
          :class="{ expanded: navOpen }"
        >
          <template v-for="([title, icon], i) in nav" :key="title">
            <button
              v-if="i !== 5"
              :aria-current="
                i === page || (page === 5 && i === 7) ? 'page' : undefined
              "
              @click="go(i)"
            >
              <component :is="icon" /><span>{{ title }}</span
              ><span
                v-if="(i === 6 && busy) || (i === 2 && drafts.size)"
                class="pin"
              />
            </button>
          </template>
          <span class="indicator" />
        </nav>
        <div class="drag-space"></div>
        <div v-if="s && !showUpdate" class="utilities">
          <button
            class="text orientation"
            :title="
              (vertical ? '切换为横向导航' : '切换为竖向导航') +
              ' (Ctrl+Shift+B)'
            "
            :aria-label="vertical ? '切换为横向导航' : '切换为竖向导航'"
            :aria-pressed="vertical"
            @click="toggleLayout"
          >
            <PanelTop v-if="vertical" class="ink-in" /><PanelLeft
              v-else
              class="ink-in"
            />
          </button>
          <button
            v-if="form?.command_palette"
            class="text search"
            title="搜索页面和操作 (Ctrl K)"
            aria-label="搜索"
            @click="command"
          >
            <Search /><kbd>Ctrl K</kbd>
          </button>
          <button
            class="text"
            title="刷新"
            aria-label="刷新"
            :disabled="!!busy || refreshing"
            @click="reload"
          >
            <RefreshCcw :class="{ spin: refreshing }" />
          </button>
          <button
            class="text"
            :disabled="!!busy || refreshing"
            title="切换主题"
            aria-label="切换主题并保存"
            @click="toggleTheme"
          >
            <Sun v-if="dark" class="ink-in" /><Moon v-else class="ink-in" />
          </button>
        </div>
      </div>
    </TitleBar>
    <Transition name="fade"
      ><div class="nav-shade" v-if="navOpen" @click="navOpen = false"
    /></Transition>
    <main
      v-if="s && form"
      ref="viewport"
      :inert="modalOpen || closing"
      :class="['page-' + page, { wide: studioOpen }]"
    >
      <div :key="page" class="content">
        <Dashboard
          v-if="page === 0"
          :s="s"
          :source="sourceName"
          :time="time"
          :busy="locked"
          :dark="dark"
          @go="go"
          @act="act"
          @models="serviceSettings"
          @game="gameSettings"
        />
        <Packages
          v-if="page === 1"
          :status="s"
          :busy="
            busy ?? (applying ? 'enhance' : switchingGame ? 'save' : undefined)
          "
          @settings="gameSettings"
          @act="act"
          @modal="managing = $event"
        />
        <Workbench
          v-if="page === 2"
          :refresh="refresh"
          @lock="providerLock"
          @mode="chooseMode"
          @cancel="cancel"
          :cancelling="cancelling"
          :status="s"
          :busy="locked"
          :scanning="busy === 'scan'"
          :studio="studio"
          :review="review"
          @notify="toast"
          @panel="managing = $event"
          @act="act"
          :canvas="!!form.translation_canvas"
          :translation-mode="form.mode"
          @packages="go(1)"
          @settings="serviceSettings"
          @game="gameSettings"
        />
        <Enhance
          v-if="page === 3"
          :status="s"
          :form="form"
          :applying="applying"
          :failure="failure"
          :blocked="!!drafts.size"
          @packages="go(1)"
        />
        <LaunchSettings
          v-if="page === 4"
          :status="s"
          :form="form"
          :busy="locked"
          @act="act"
          @copy="copy"
        />
        <template v-if="page === 5"
          ><div class="page-head bar">
            <h1>工具</h1>
            <button class="text" @click="go(7)"><ChevronLeft />返回设置</button>
          </div>
          <section class="card">
            <div class="bar">
              <div class="grow">
                <b>全量游戏资源</b>
                <p>根据官方清单补齐缺失资源，保留已有 Unity 缓存。</p>
              </div>
              <button @click="act('bundle_scan')"><Search />扫描资源</button>
              <button class="primary" @click="act('bundles')">
                <Download />预下载
              </button>
            </div>
            <div v-if="s.bundles" class="bundleReport">
              <small
                >{{ s.bundles.source }} ·
                {{ time(s.bundles.time / 1000) }}</small
              >
              <p>
                共 {{ s.bundles.total }} 个远程包　缺少
                {{ s.bundles.missing }} 个　未映射
                {{ s.bundles.unmapped.length }} 个
                <span v-if="s.bundles.written == null"
                  >　预计 {{ (s.bundles.bytes / 1048576).toFixed(1) }} MiB</span
                ><span v-else>　已写入 {{ s.bundles.written }} 个</span>
              </p>
              <p v-if="s.bundles.cancelled">
                已取消。下次运行将重新检查已有文件并继续下载。
              </p>
              <details v-if="s.bundles.failed?.length">
                <summary>查看失败项 ({{ s.bundles.failed.length }})</summary>
                <p class="wrap" v-for="r in s.bundles.failed" :key="r.file">
                  {{ r.file }} · {{ r.error }}
                </p>
              </details>
            </div>
          </section>
          <section class="card rows">
            <div class="line" v-for="[a, ic, title, desc] of tools" :key="a">
              <component :is="ic" />
              <div class="grow">
                <b>{{ title }}</b>
                <p>{{ desc }}</p>
              </div>
              <button
                :aria-label="'运行' + title"
                @click="act(a, { id: 'notice' })"
              >
                运行<ArrowUpRight />
              </button>
            </div>
          </section>
          <section class="card rows" v-if="s.network.length">
            <div v-for="r in s.network" class="line">
              <b class="grow mono">{{ r.host }}</b
              ><small>{{ r.status ? "HTTP " + r.status : "未连接" }}</small
              >{{ r.ms }} ms
            </div>
          </section>
          <div class="bar">
            <button @click="act('folder', { id: 'repacked' })">
              重打包目录
            </button>
            <button @click="act('folder', { id: 'extract' })">提取目录</button
            ><button @click="act('folder', { id: 'logs' })">诊断目录</button>
          </div></template
        >
        <Tasks
          v-if="page === 6"
          :history="s.history"
          :time="time"
          :busy="locked"
          @open="act('folder', { id: 'logs' })"
        />
        <template v-if="page === 7"
          ><div class="bar page-head">
            <h1>设置</h1>
            <small class="autosave" :class="{ changed: dirty }"
              ><LoaderCircle v-if="writing" class="spin" /><Check
                v-else-if="!dirty"
              />{{
                writing ? "正在保存…" : dirty ? "等待自动保存" : "偏好自动保存"
              }}</small
            >
          </div>
          <div class="prefs-grid">
            <div class="prefs-links" aria-label="设置分区">
              <button
                class="text"
                v-for="[id, name, icon] in settingsAreas"
                :key="id"
                @click="jump(id)"
              >
                <component :is="icon" />{{ name }}
              </button>
              <button class="text more-tools" @click="go(5)">
                <Wrench />资源与其他工具<ArrowUpRight />
              </button>
            </div>
            <div class="prefs-body">
              <h2 id="general" tabindex="-1">通用</h2>
              <section class="card settings">
                <label
                  >游戏目录
                  <div class="bar">
                    <input
                      id="game"
                      v-model="form.game"
                      @keydown.enter.prevent="flush()"
                      :disabled="locked"
                      placeholder="LimbusCompany.exe 所在目录"
                    /><button :disabled="locked" @click="act('choose')">
                      <FolderOpen />选择
                    </button>
                  </div></label
                >
                <label
                  >外观<select v-model="form.theme">
                    <option value="dark">深色</option>
                    <option value="light">浅色</option>
                    <option value="system">跟随系统</option>
                  </select></label
                >
                <label
                  >命令搜索 · Ctrl+K<input
                    type="checkbox"
                    class="switch"
                    v-model="form.command_palette"
                    aria-label="启用命令搜索"
                /></label>
                <label
                  >应用数据
                  <div class="bar">
                    <input readonly :value="s.root" /><button
                      @click="act('folder')"
                    >
                      打开
                    </button>
                  </div></label
                >
              </section>

              <Providers
                :status="s"
                :busy="locked"
                @lock="providerLock"
                @modal="managing = $event"
                :refresh="refresh"
                @notify="toast"
              />
              <h2 id="translation" tabindex="-1">翻译偏好</h2>
              <section class="card settings">
                <label class="canvas-setting"
                  ><div>
                    <b>翻译工作台画布</b>
                    <p>
                      默认使用简约版。开启后可拖动卡片、连接模型并查看译文回传。
                    </p>
                  </div>
                  <input
                    type="checkbox"
                    aria-label="翻译工作台画布"
                    class="switch"
                    v-model="form.translation_canvas"
                /></label>
                <label
                  >翻译模式<select v-model="form.mode">
                    <option value="quick">快速 · 单轮翻译</option>
                    <option value="standard">标准 · 问题复核</option>
                    <option value="quality">精校 · 全量二次审校</option>
                  </select></label
                >
                <label
                  >默认原文<select v-model="form.lang">
                    <option value="kr">韩国语</option>
                    <option value="jp">日语</option>
                    <option value="en">英语</option>
                  </select></label
                >
                <label
                  >按文体整理标点<input
                    type="checkbox"
                    class="switch"
                    v-model="form.short"
                /></label>
              </section>
              <p>当前翻译记忆 {{ s.memory }} 条。新偏好从下一次任务生效。</p>
              <h2 id="storage" tabindex="-1">存储管理</h2>
              <section class="card rows">
                <label class="line"
                  ><div class="grow">
                    <b>优选 CDN 节点</b>
                    <p>用于下载游戏资源和三语原文，不写入系统 hosts。</p>
                  </div>
                  <input
                    class="switch"
                    type="checkbox"
                    v-model="form.optimize_cdn"
                /></label>
                <div class="line">
                  <div class="grow wrap">
                    <b>Unity 游戏缓存</b>
                    <p>{{ s.location || "未找到缓存路径" }}</p>
                  </div>
                  <button v-if="s.moved" @click="act('return_cache')">
                    迁回原盘</button
                  ><button v-else @click="act('migrate')">迁移缓存</button>
                </div>
              </section>
              <div class="bar">
                <button @click="act('clear_cache')">清理下载与提取缓存</button
                ><button @click="act('folder', { id: 'packages' })">
                  打开汉化库
                </button>
              </div>
              <h2 id="about" tabindex="-1">关于</h2>
              <p>
                LCTA Neo {{ s.version }} · 独立社区项目。零协会译文由 Localize
                Limbus Company 按 CC BY-NC-SA 4.0 发布。
              </p>
              <details class="license">
                <summary>加载提示 · Localize Limbus Company</summary>
                <pre>{{ loadingLicense }}</pre>
              </details>
              <details class="license">
                <summary>Lobe Icons 供应商品牌图标许可</summary>
                <pre>{{ logosLicense }}</pre>
              </details>
              <details class="license">
                <summary>Google Sans Flex 字体许可</summary>
                <pre>{{ fontLicense }}</pre>
              </details>
            </div>
          </div></template
        >
      </div>
    </main>
    <main v-else class="blank" role="status">
      <template v-if="bootError"
        ><CircleAlert />
        <h2>无法读取本地数据</h2>
        <p class="wrap">{{ bootError }}</p>
        <button @click="boot">重新载入</button></template
      >
      <template v-else
        ><LoaderCircle class="spin" />
        <p>正在读取本地数据</p></template
      >
    </main>
    <footer v-if="s" class="system-line" :inert="modalOpen || closing">
      <div>
        <button
          class="text"
          @click="gameSettings"
          :title="s.config.game || '选择游戏目录'"
        >
          <span class="lamp" :class="{ live: s.valid }" />{{
            s.valid ? "已连接游戏目录" : "待配置游戏目录"
          }}
        </button>
        <span class="split"></span>
        <button
          class="text trim"
          @click="go(1)"
          :title="s.active || '尚未启用汉化'"
        >
          <Package /><span class="trim">{{ current(s) }}</span>
        </button>
        <span class="grow" />
        <button v-if="drafts.size" class="text changed" @click="go(2)">
          {{ drafts.size }} 条未保存
        </button>
        <button class="text memory" @click="go(2)">
          <Database />翻译记忆 {{ (s.memory || 0).toLocaleString() }}
        </button>
        <button
          class="text version"
          @click="
            go(7);
            jump('about');
          "
        >
          v{{ s.version }}
        </button>
      </div>
    </footer>
  </div>
  <Modal :open="showUpdate" title="发现新版本" locked plain>
    <h2>发现新版本 {{ updateVersion }}</h2>
    <p>
      当前版本 {{ s?.version }}。新版已下载并通过签名校验，安装时会关闭并重启
      LCTA Neo。
    </p>
    <p v-if="updateError" role="alert" class="wrap danger">{{ updateError }}</p>
    <div class="bar">
      <button
        class="text"
        :disabled="!!busy"
        @click="chooseUpdate('skip_update')"
      >
        不再提示该版本</button
      ><span class="grow" />
      <button autofocus :disabled="!!busy" @click="updateVersion = ''">
        忽略</button
      ><button
        class="primary"
        :disabled="!!busy"
        @click="chooseUpdate('apply_update')"
      >
        安装
      </button>
    </div>
  </Modal>
  <div class="signals" :inert="modalOpen">
    <Transition name="signal">
      <div
        class="status task-progress"
        role="status"
        v-if="statusVisible && busy && !inlineProgress"
      >
        <LoaderCircle class="spin" />
        <div class="grow wrap">
          <b>{{ cancelling ? "正在取消…" : stage }}</b>
          <p v-if="stats">
            {{ stats.completed }} / {{ stats.total }} ·
            {{ stats.speed.toFixed(1) }} 条/秒 ·
            {{ stats.eta == null ? "估算中" : "约 " + stats.eta + " 秒" }}
          </p>
          <progress v-if="percent" :value="percent" max="100" />
        </div>
        <button
          v-if="cancellable.has(busy)"
          :disabled="cancelling"
          @click="cancel"
        >
          取消
        </button>
      </div>
    </Transition>
    <Transition name="signal">
      <div class="status" :class="{ error }" v-if="note" role="status">
        <CircleAlert v-if="error" /><Check v-else /><span class="wrap grow">{{
          note
        }}</span>
        <button aria-label="关闭通知" class="text" @click="note = ''">
          <X />
        </button>
      </div>
    </Transition>
  </div>
  <Overlay
    :open="!!dialog"
    :label="dialog === 'search' ? '搜索页面和操作' : dialogTitle"
    @close="dialog = ''"
  >
    <section class="modal" :class="{ palette: dialog === 'search' }">
      <template v-if="dialog === 'search'">
        <div class="bar query">
          <Search /><input
            ref="searchEl"
            v-model="search"
            placeholder="搜索页面和操作"
            aria-label="搜索页面和操作"
            autofocus
            role="combobox"
            aria-controls="cmd-results"
            aria-expanded="true"
            :aria-activedescendant="
              found.length ? 'result-' + searchIndex : undefined
            "
            @keydown.down.prevent="stepResult(1)"
            @keydown.up.prevent="stepResult(-1)"
            @keydown.enter.prevent="
              !$event.isComposing && chooseResult(searchIndex)
            "
          /><kbd>Esc</kbd>
        </div>
        <div class="results" role="listbox" id="cmd-results">
          <button
            v-for="(r, i) in found"
            :key="r.n"
            role="option"
            :aria-selected="searchIndex === i"
            :id="'result-' + i"
            @click="chooseResult(i)"
            @pointermove="searchIndex = i"
          >
            <span>{{ r.n }}</span
            ><ArrowDownLeft v-if="i === searchIndex" /><ArrowRight v-else />
          </button>
          <div class="blank" v-if="!found.length">
            <Search />
            <p>没有匹配的结果</p>
          </div>
        </div>
      </template>
      <template v-else>
        <div class="bar">
          <h2 class="grow">{{ dialogTitle }}</h2>
          <button class="text" aria-label="关闭" @click="dialog = ''">
            <X />
          </button>
        </div>
        <p class="wrap">{{ dialog }}</p>
        <div class="bar end">
          <button @click="dialog = ''" autofocus>取消</button>
          <template v-if="afterSave"
            ><button class="text danger" @click="nextStep">放弃修改</button
            ><button class="primary" @click="saveBefore">
              保存并继续
            </button></template
          >
          <button v-else class="primary" @click="nextStep">继续</button>
        </div>
      </template>
    </section>
  </Overlay>
</template>
