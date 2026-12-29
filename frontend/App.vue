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
  CaseSensitive,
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
  Plus,
  History,
  FolderOpen,
  Check,
  CircleAlert,
  Sun,
  Moon,
  RefreshCcw,
  RotateCcw,
  Trash2,
  X,
  LoaderCircle,
  Activity,
  Download,
  Box,
  BookOpen,
  Copy,
  ShieldCheck,
} from "lucide-vue-next";
import {
  request,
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
import WindowControls from "./WindowControls.vue";
import { dragTitle, maximize, useNavLayout } from "./window";
import "./window.css";
import { PanelLeft, PanelTop } from "lucide-vue-next";
import Overlay from "./Overlay.vue";
import { createSession, type Patch } from "./studio/session";
import { useDesktop, useIndicator, depart, reduced } from "./motion";
import { getCurrentWindow } from "@tauri-apps/api/window";
import Workbench from "./Workbench.vue";
import Providers from "./Providers.vue";
import logosLicense from "./assets/providers/LobeHub-LICENSE.txt?raw";
import fontLicense from "./assets/Google-Sans-Flex-LICENSE.txt?raw";
const settingsAreas = [
  ["general", "通用", Settings2],
  ["services", "模型服务", Cpu],
  ["translation", "翻译偏好", Languages],
  ["storage", "存储管理", HardDrive],
  ["updates", "软件更新", Download],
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
const stats = ref<Stats>(),
  font = ref(""),
  bubble = computed({
    get: () => form.value?.presets?.find((n) => [3, 4, 8].includes(n)) ?? -1,
    set: (n: number) => {
      if (form.value)
        form.value.presets = [
          ...form.value.presets.filter((k) => ![3, 4, 8].includes(k)),
          ...(n === -1 ? [] : [n]),
        ];
    },
  });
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
function selectSource(source: string) {
  if (
    !form.value ||
    !s.value ||
    busy.value ||
    refreshing.value ||
    source === s.value.config.source
  )
    return;
  form.value.source = source;
  if (source === "local") form.value.auto_update = false;
  act("save", {
    config: {
      ...s.value.config,
      source,
      auto_update: source === "local" ? false : s.value.config.auto_update,
    },
  });
}
const presets = [
  [0, "调爪文本替换"],
  [5, "随机加载文本"],
  [7, "事件美化"],
] as const;
const toggles = [
  [
    "progress_window",
    "独立启动窗口",
    "显示准备进度和游戏运行时间。启动游戏后可以隐藏窗口。",
  ],
  [
    "crash_logs",
    "异常退出时打包日志",
    "仅保存到本机 logs 目录，请检查内容后再分享。",
  ],
  [
    "bundles",
    "启动前预下载全部游戏资源",
    "使用官方清单更新 Unity 缓存，首次运行可能需要数十 GB。",
  ],
  [
    "notice",
    "启动前同步已缓存的公告",
    "从 notice.lcta.top 获取译文，保留原公告备份。",
  ],
  [
    "auto_update",
    "启动前更新汉化",
    "按汉化管理中的来源更新。本地来源不会联网。",
  ],
  ["preload", "启动前预下载原文", "缓存游戏版本对应的 KR、EN 和 JP 文件。"],
  [
    "sync_presets",
    "启动前同步文本增强",
    "更新选中的调爪资源，有变化时应用到汉化副本。",
  ],
] as const;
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
  apply_update:
    "将退出程序，安装已验证的更新并重启。旧版会保存在应用数据的 updates 目录中。请先保存正在编辑的译稿。",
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
    "将生成新的 Neo 语言目录并切换游戏语言。原配置会先备份。合并译文时只使用最近一次导出的文件或批次。",
  change: "切换当前游戏语言并备份原配置。",
  remove: "备份后卸载所选 Neo 语言包。",
  restore: "将游戏语言设置恢复至上一次操作前。",
  translate:
    "会向设置中的模型服务发送选中文本、相关上下文及命中术语，可能产生费用。",
  launch: "将按启动器配置准备资源并运行游戏。",
  fetch:
    "将从当前来源下载到本地库，保留当前游戏语言。缺少字体时会下载默认中文字体。",
  setup:
    "将下载并启用 LCTAAU 完整预翻译包，沿用已选字体。不会修改 Steam 启动项，可以在首页撤销。",
  undo_setup: "将恢复之前的游戏语言和汉化来源，保留下载的包。",
  enhance:
    "保存增强偏好并应用到新的汉化副本，原语言包保留。已选调爪资源将从蓝奏云同步。",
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
const networkVisible = computed(
  () => page.value === 2 && studio.state.view === "network",
);
const studioOpen = computed(
  () => page.value === 2 && !!project.value && !networkVisible.value,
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
  if (busy.value || refreshing.value || !s.value || !form.value) return;
  studio.state.offline = mode === "offline";
  if (mode === "offline" || mode === s.value.config.mode) return;
  form.value.mode = mode;
  act("save", { config: { ...s.value.config, mode } });
}
const saved = computed(() => s.value?.config);
const dirtyConfig = computed(() => {
  if (!saved.value || !form.value) return false;
  return (
    [
      "game",
      "theme",
      "mode",
      "lang",
      "short",
      "auto_check",
      "update_feed",
      "optimize_cdn",
      "spacing",
      "highlight",
      "presets",
      ...toggles.map(([key]) => key),
    ] as const
  ).some((k) => {
    if (k === "presets") {
      const canonical = (ids: number[]) =>
        [...new Set(ids)].sort((a, b) => a - b).join(",");
      return canonical(form.value!.presets) !== canonical(saved.value!.presets);
    }
    return form.value![k] !== saved.value![k];
  });
});
const changingDraft = new Set<Action>([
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
  "check_update",
  "fetch",
  "setup",
  "migrate",
  "return_cache",
  "enhance",
  "sync_presets",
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
  s.value = result;
  if (!form.value) {
    form.value = { ...result.config };
    syncTheme();
  }
}
async function reload() {
  if (busy.value || refreshing.value) return;
  refreshing.value = true;
  try {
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
  if (busy.value || !project.value || refreshing.value) return false;
  busy.value = "review";
  try {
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
          document.hidden ? 1200 : networkVisible.value ? 170 : 350,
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
  if (busy.value || refreshing.value) return toast("请等待当前操作结束", true);
  const id = String(args.id || "");
  if (
    !yes &&
    !discard &&
    drafts.size &&
    changingDraft.has(action) &&
    (action !== "drop" || args.original)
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
      (action === "batch"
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
            " 发送原文、相关上下文和术语，可能产生费用。校验通过后导出。"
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
            ? sourceName.value + " · " + confirm[action]
            : confirm[action]) +
      (args.files
        ? " 文件数 " + (args.files as string[]).length
        : ["change", "remove", "install"].includes(action) &&
            id &&
            !id.startsWith("@")
          ? " " + id
          : "");
    return;
  }

  dialog.value = "";
  busy.value = action;
  const originalPage = navigation;
  const previous = studio.activity.value;
  if (routed.has(action)) note.value = "";
  startActivity(action, args);
  trackProgress(action);
  try {
    const r = await request<{
      path?: string;
      message?: string;
      file?: string;
      traffic?: Traffic;
    }>(action, args);
    endActivity(action, r?.traffic);
    if (r?.path && form.value) form.value.game = r.path;
    if (r?.file && Array.isArray((r as Project).rows)) {
      studio.open(r as Project, action === "rules" || action === "translate");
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
      if (s.value && form.value) {
        // Preserve edits on unrelated preference pages.
        if (action === "setup" || action === "undo_setup") {
          form.value.source = s.value.config.source;
          form.value.configured = s.value.config.configured;
        } else if (action === "drop" && !r?.file)
          form.value.game = s.value.config.game;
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
    if (action === "save" && s.value && form.value) {
      form.value.source = s.value.config.source;
      form.value.auto_update = s.value.config.auto_update;
      form.value.theme = s.value.config.theme;
      form.value.mode = s.value.config.mode;
    }
    await refresh().catch(() => {});
  } finally {
    job++;
    clearTimeout(progressDelay);
    clearTimeout(poll);
    statusVisible.value = false;
    busy.value = undefined;
  }
}
function save() {
  if (form.value) act("save", { config: form.value });
}
function toggleTheme() {
  if (!s.value || !form.value || busy.value || refreshing.value) return;
  const target = dark.value ? "light" : "dark";
  form.value.theme = target;
  act("save", { config: { ...s.value.config, theme: target } });
}
function command() {
  if (dialog.value || managing.value) return;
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
  if (e.ctrlKey && e.key.toLowerCase() === "k") {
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
    save();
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
    managing.value ||
    dialog.value ||
    busy.value ||
    refreshing.value ||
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
      dialog.value ||
      busy.value ||
      document.querySelector("dialog[open]")
    ) {
      checkDrop = true;
      return;
    }
    lastDrop = v.token;
    if (v.kind === "不支持的格式")
      return toast("支持游戏目录、汉化包、原文 JSON 和字体", true);
    afterSave = undefined;
    pending.value = () =>
      act("drop", { token: v.token, original: v.kind === "打开翻译原文" });
    dialogTitle.value = v.kind;
    dialog.value = v.path;
  } catch (e) {
    toast(String(e), true);
  }
}
async function leave() {
  if (closing.value) return;
  closing.value = true;
  const animation = await depart(document.getElementById("app"));
  try {
    await getCurrentWindow().destroy();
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
  if (document.querySelector("dialog[open]")) {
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
  if (dirtyConfig.value) {
    dialogTitle.value = "退出 LCTA Neo";
    dialog.value = "尚有未保存的设置。继续退出将丢弃这些设置。";
    pending.value = leave;
    return;
  }
  leave();
}
useDesktop(receiveDrop, requestClose, toast);
async function boot() {
  bootError.value = "";
  try {
    await refresh(true);
    await nextTick();
    await request("ready");
    if (checkDrop) receiveDrop();
    if (
      s.value?.config.auto_check &&
      s.value.config.update_feed &&
      !s.value.pendingVersion
    )
      act("check_update");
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
watch([busy, dialog, managing, refreshing], () => {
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
    <header class="top" @mousedown.self="dragTitle" @dblclick.self="maximize">
      <div class="top-inner" @mousedown="dragTitle" @dblclick="maximize">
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
        <div class="utilities">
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
            title="切换主题并保存"
            aria-label="切换主题并保存"
            @click="toggleTheme"
          >
            <Sun v-if="dark" class="ink-in" /><Moon v-else class="ink-in" />
          </button>
        </div>
        <WindowControls @close="requestClose" @error="toast($event, true)" />
      </div>
    </header>
    <Transition name="fade"
      ><div class="nav-shade" v-if="navOpen" @click="navOpen = false"
    /></Transition>
    <main
      v-if="s && form"
      ref="viewport"
      :class="['page-' + page, { wide: studioOpen }]"
    >
      <div :key="page" class="content">
        <Dashboard
          v-if="page === 0"
          :s="s"
          :source="sourceName"
          :time="time"
          :busy="!!busy"
          :dark="dark"
          @go="go"
          @act="act"
          @models="serviceSettings"
          @game="gameSettings"
        />
        <template v-if="page === 1"
          ><div class="bar page-head">
            <div class="grow">
              <h1>汉化管理</h1>
              <p>拖入汉化包、字体或游戏目录即可预览操作。</p>
            </div>
            <button @click="act('import', { id: 'directory' })">文件夹</button>
            <button @click="act('import')"><Plus />导入包</button>
          </div>
          <h2>更新来源 <small>手动获取与启动器共用</small></h2>
          <div class="sources">
            <button
              v-for="[id, title, desc] of sources"
              :key="id"
              :disabled="!!busy || refreshing"
              :aria-pressed="s.config.source === id"
              @click="selectSource(id)"
            >
              <div class="source-id">
                <span>{{
                  id === "local"
                    ? "ZIP"
                    : id === "ourplay"
                      ? "OP"
                      : id === "fun"
                        ? "OP+"
                        : id.toUpperCase()
                }}</span
                ><Check v-if="s.config.source === id" />
              </div>
              <b>{{ title }}</b
              ><small>{{ desc }}</small>
            </button>
          </div>
          <div class="bar sourceAction">
            <p class="grow">
              {{
                s.config.source === "au"
                  ? "完整使用维护者发布的预翻译文本，直接部署。"
                  : s.config.source === "local"
                    ? "导入后在本地库中部署，启动时不检查新版本。"
                    : s.config.source === "llc"
                      ? "使用 Localize Limbus Company 发布的汉化包。"
                      : "根据游戏的桌面版结构转换，无法确定时保留参考译文或原文。"
              }}
            </p>
            <button
              v-if="['ourplay', 'fun'].includes(s.config.source)"
              @click="act('mobile')"
            >
              转换手机 ZIP
            </button>
            <button
              v-if="s.config.source !== 'local'"
              class="primary"
              :disabled="!!busy"
              @click="act('fetch')"
            >
              <Download />获取汉化
            </button>
          </div>
          <p v-if="s.coverage && ['ourplay', 'fun'].includes(s.config.source)">
            上次转换 · 手机译文 {{ s.coverage.mobile }} · 参考译文
            {{ s.coverage.reference }} · 保留原文 {{ s.coverage.original }} ·
            歧义
            {{ s.coverage.ambiguous }}
          </p>
          <h2>字体</h2>
          <section class="card bar fontChoice">
            <span class="font-proof" aria-hidden="true">Aa</span>
            <div class="grow">
              <b>{{ s.font?.name || "沿用汉化包字体" }}</b>
              <p>选择后立即替换当前汉化，之后安装或切换时自动沿用。</p>
            </div>
            <select
              aria-label="选择系统字体"
              v-model="font"
              :disabled="!!busy"
              @change="
                act('font', { id: font });
                font = '';
              "
            >
              <option value="" disabled>选择系统字体</option>
              <option v-for="f in s.fonts" :value="f" :key="f">{{ f }}</option>
            </select>
            <button :disabled="!!busy" @click="act('font')">
              <Plus />导入字体
            </button>
          </section>
          <h2>
            本地库 <small>{{ s.packages.length }} 个汉化包</small>
          </h2>
          <section class="card rows">
            <div class="line" v-for="id in s.packages" :key="id">
              <Package /><b class="trim grow">{{ id }}</b
              ><button @click="act('install', { id })">部署并启用</button>
            </div>
            <div v-if="s.canApply" class="line">
              <Languages /><b class="grow">最近一次导出 + 当前汉化</b
              ><button @click="act('install', { id: '@translation' })">
                合并并启用
              </button>
            </div>
            <div v-if="!s.packages.length && !s.canApply" class="blank">
              <Package />
              <p>支持 ZIP、7z 和已解压的语言包</p>
            </div>
          </section>
          <h2>
            游戏中的语言包
            <button class="text" @click="act('restore')">
              <RotateCcw />恢复配置
            </button>
          </h2>
          <section class="card rows">
            <div v-if="!s.installed.length" class="line">
              尚未检测到游戏语言包
            </div>
            <div v-for="id in s.installed" class="line">
              <span class="grow">{{ id }}</span
              ><span v-if="s.active === id" class="pill">当前使用</span
              ><template v-else
                ><button @click="act('change', { id })">切换</button
                ><button
                  v-if="id.startsWith('Neo_')"
                  title="卸载"
                  @click="act('remove', { id })"
                >
                  <Trash2 /></button
              ></template>
            </div></section
        ></template>
        <Workbench
          v-if="page === 2"
          :refresh="refresh"
          @lock="providerLock"
          @mode="chooseMode"
          @cancel="cancel"
          :cancelling="cancelling"
          :status="s"
          :busy="!!busy || refreshing"
          :studio="studio"
          :review="review"
          @notify="toast"
          @panel="managing = $event"
          @act="act"
          @settings="serviceSettings"
        />
        <template v-if="page === 3">
          <div class="bar page-head">
            <h1>文本增强</h1>
            <button @click="go(4)">启动器设置<ArrowRight /></button>
          </div>
          <p>
            保留原语言包。保存后用于后续部署，也可以直接生成并启用增强副本。
          </p>
          <div class="enhancement">
            <section>
              <h2>技能排版</h2>
              <section class="card rows">
                <label class="line"
                  ><span class="grow">紧凑技能标点</span
                  ><input type="checkbox" class="switch" v-model="form.spacing"
                /></label>
                <label class="line"
                  ><span class="grow">技能数字加粗</span
                  ><input
                    type="checkbox"
                    class="switch"
                    v-model="form.highlight"
                /></label>
              </section>
              <h2>调爪文本资源</h2>
              <section class="card rows">
                <label class="line"
                  ><span class="grow">战斗气泡</span
                  ><select v-model.number="bubble">
                    <option :value="-1">跟随汉化包</option>
                    <option :value="3">彩色</option>
                    <option :value="4">无色</option>
                    <option :value="8">旧翻译版</option>
                  </select></label
                >
                <label v-for="[id, label] of presets" :key="id" class="line"
                  ><span class="grow">{{ label }}</span
                  ><input
                    type="checkbox"
                    class="switch"
                    v-model="form.presets"
                    :value="id"
                /></label>
              </section>
            </section>
            <section class="type-proof">
              <h2>效果预览 <small>技能排版</small></h2>
              <div class="proof-sheet">
                <div class="bar"><CaseSensitive /><span>原始文本</span></div>
                <p>命中时，施加 3 层震颤（每回合1次）</p>
                <div class="bar"><Check /><span>应用后</span></div>
                <p :key="String(form.spacing) + form.highlight" class="ink-in">
                  命中时，施加 <strong v-if="form.highlight">3</strong
                  ><template v-else>3</template> 层震颤{{
                    form.spacing ? "(每回合1次)" : "（每回合1次）"
                  }}
                </p>
              </div>
              <p>调爪资源将在同步后应用到汉化副本。</p>
            </section>
          </div>
          <div class="bar settings-actions">
            <button @click="act('sync_presets', { config: form })">
              保存并同步
            </button>
            <button
              class="primary"
              :disabled="!s.active"
              @click="act('enhance', { config: form })"
            >
              应用到当前汉化
            </button>
            <button @click="act('restore')">恢复上次语言</button>
          </div>
        </template>
        <template v-if="page === 4"
          ><div class="bar page-head">
            <div class="grow">
              <h1>启动器</h1>
              <p>按保存的配置准备游戏。自动操作会延长启动时间。</p>
            </div>
            <button @click="save()">保存启动配置</button>
            <button class="primary" @click="act('launch')">
              <Play />启动游戏
            </button>
          </div>
          <div class="launch-split">
            <section>
              <h2>
                工作模式
                <small
                  >{{ toggles.filter(([key]) => form?.[key]).length }} /
                  {{ toggles.length }} 已启用</small
                >
              </h2>
              <section class="card rows">
                <label v-for="[k, title, desc] of toggles" class="line"
                  ><div class="grow">
                    <b>{{ title }}</b>
                    <p>{{ desc }}</p>
                  </div>
                  <input
                    type="checkbox"
                    class="switch"
                    :disabled="k === 'auto_update' && form.source === 'local'"
                    v-model="form[k]"
                /></label>
              </section>
            </section>
            <section>
              <h2>Steam 启动选项</h2>
              <section class="card">
                <p>
                  将以下命令粘贴至 Steam 的游戏属性 › 通用 › 启动选项。移动 EXE
                  后需更新路径。
                </p>
                <div class="bar">
                  <input class="mono grow" readonly :value="s.steam" /><button
                    @click="copy"
                  >
                    <Copy />复制
                  </button>
                </div>
                <div class="bar steamControls">
                  <button @click="act('steam')">写入并备份</button
                  ><button @click="act('steam_restore')">还原启动项</button>
                </div>
              </section>
              <div class="steam-note">
                <Play />
                <div>
                  <b>{{ s.valid ? "游戏目录已就绪" : "尚未配置游戏" }}</b>
                  <p class="wrap">
                    {{ s.config.game || "请先选择游戏安装目录" }}
                  </p>
                </div>
              </div>
            </section>
          </div></template
        >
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
          :busy="!!busy || refreshing"
          @open="act('folder', { id: 'logs' })"
        />
        <template v-if="page === 7"
          ><div class="bar page-head">
            <h1>设置</h1>
            <small v-if="dirtyConfig" class="changed">有未保存的修改</small>
            <button class="primary" @click="save()"><Check />保存设置</button>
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
                      placeholder="LimbusCompany.exe 所在目录"
                    /><button @click="act('choose')"><FolderOpen />选择</button>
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
                :busy="!!busy || refreshing"
                @lock="providerLock"
                @modal="managing = $event"
                :refresh="refresh"
                @notify="toast"
              />
              <h2 id="translation" tabindex="-1">翻译偏好</h2>
              <section class="card settings">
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
              <p>当前翻译记忆 {{ s.memory }} 条。翻译偏好在保存设置后生效。</p>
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
              <h2 id="updates" tabindex="-1">
                软件更新 <small>当前版本 {{ s.version }}</small>
              </h2>
              <section class="card settings">
                <label
                  >清单地址<input
                    v-model.trim="form.update_feed"
                    placeholder="HTTPS 地址 · latest.json"
                /></label>
                <label
                  >启动时自动检查<input
                    v-model="form.auto_check"
                    class="switch"
                    type="checkbox"
                /></label>
              </section>
              <p>
                保存设置后生效。仅接收本项目签名的更新。离线导入时，清单与新版
                EXE 应放在同一文件夹。
              </p>
              <div class="bar" style="margin-top: 12px">
                <button
                  :disabled="!s.config.update_feed"
                  @click="act('check_update')"
                >
                  检查并下载
                </button>
                <button @click="act('local_update')">导入本地更新</button>
                <button
                  class="primary"
                  v-if="s.pendingVersion"
                  @click="act('apply_update')"
                >
                  重启安装 {{ s.pendingVersion }}
                </button>
              </div>
              <h2 id="about" tabindex="-1">关于</h2>
              <p>
                LCTA Neo {{ s.version }} · 独立社区项目。零协会译文由 Localize
                Limbus Company 按 CC BY-NC-SA 4.0 发布。
              </p>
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
    <main v-else class="blank">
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
    <footer v-if="s" class="system-line">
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
          <Package /><span class="trim">{{ s.active || "未启用汉化" }}</span>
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
  <div class="signals">
    <Transition name="signal">
      <div
        class="status task-progress"
        role="status"
        v-if="
          statusVisible &&
          busy &&
          !(networkVisible && studio.activity.value?.running)
        "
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
