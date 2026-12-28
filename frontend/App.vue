<script setup lang="ts">
import {
  ref,
  computed,
  watch,
  onMounted,
  onBeforeUnmount,
  nextTick,
} from "vue";
import {
  Home,
  Package,
  Languages,
  Layers3,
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
  ChevronRight,
  Sun,
  Moon,
  RefreshCcw,
  RotateCcw,
  Trash2,
  X,
  LoaderCircle,
  Activity,
  Download,
  FileJson,
  Box,
  BookOpen,
  Copy,
  Terminal,
  ShieldCheck,
} from "lucide-vue-next";
import {
  request,
  dropped,
  type Stats,
  task,
  titles,
  type Action,
  type Project,
  type Status,
  type Config,
} from "./bridge";
import Skyline from "./Skyline.vue";
import Workbench from "./Workbench.vue";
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
  s = ref<Status>(),
  form = ref<Config>(),
  project = ref<Project>(),
  key = ref(""),
  search = ref(""),
  searchEl = ref<HTMLInputElement>();
const busy = ref<Action>(),
  stage = ref(""),
  percent = ref(0),
  dialog = ref(""),
  note = ref(""),
  error = ref(false),
  dark = ref(true),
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
  if (!form.value || !s.value || busy.value) return;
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
const shortcuts = [
  ["获取汉化", Download, "选择来源与字体", 1],
  ["翻译文本", Languages, "打开工作台", 2],
  ["预下载原文", FileJson, "韩 · 英 · 日", "preload"],
  ["文本增强", Layers3, "技能与气泡样式", 3],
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
const checks = computed(
  () =>
    [
      ["游戏目录", s.value?.valid ? "已识别" : "需要配置", 7],
      ["当前语言", s.value?.active || "未选用", 1],
      ["模型服务", s.value?.config.model || "未配置", 7],
    ] as const,
);
const found = computed(() =>
  [
    ...nav.map(([n], i) => ({ n, run: () => go(i) })),
    ...tools.map(([a, , n]) => ({ n, run: () => act(a, { id: "notice" }) })),
    { n: "启动游戏", run: () => act("launch") },
    { n: "获取汉化", run: () => go(1) },
    { n: "导入本地语言包", run: () => act("import") },
  ].filter((t) => t.n.toLowerCase().includes(search.value.toLowerCase())),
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
let watchDrop = 0,
  lastDrop = "",
  timer = 0,
  hide = 0;
function toast(msg: string, bad = false) {
  error.value = bad;
  note.value = msg;
  clearTimeout(hide);
  hide = window.setTimeout(() => (note.value = ""), bad ? 9000 : 4200);
}
function go(i: number) {
  dialog.value = "";
  page.value = i;
  document.querySelector("main")?.scrollTo(0, 0);
}
function theme(v: string) {
  dark.value =
    v === "dark" ||
    (v === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.mode = dark.value ? "dark" : "light";
}
async function refresh() {
  s.value = await request<Status>("snapshot");
  if (!form.value) {
    form.value = { ...s.value.config };
    theme(form.value.theme);
  }
}
async function act(
  action: Action,
  args: Record<string, unknown> = {},
  yes = false,
) {
  if (busy.value) return toast("请等待当前操作结束", true);
  if (!yes && confirm[action] && (action !== "demo" || s.value?.project)) {
    pending.value = () => act(action, args, true);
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
            s.value?.config.model +
            " 发送原文、相关上下文和术语，可能产生费用。校验通过后导出。"
          : "打开所选条目并保留上一份草稿。"
        : action === "fetch"
          ? sourceName.value + " · " + confirm[action]
          : confirm[action]) +
      (args.files
        ? " 文件数 " + (args.files as string[]).length
        : " " + String(args.id || ""));
    return;
  }
  dialog.value = "";
  busy.value = action;
  stage.value = titles[action];
  stats.value = undefined;
  percent.value = 0;
  timer = window.setInterval(async () => {
    try {
      const p = await task();
      if (p && busy.value) {
        stage.value = p.cancel ? "正在取消…" : p.stage || titles[action];
        stats.value = p.stats;
        percent.value = p.percent;
      }
    } catch {}
  }, 400);
  try {
    const r = await request<{ path?: string; message?: string; file?: string }>(
      action,
      args,
    );
    if (r.path && form.value) form.value.game = r.path;
    if (r.file) {
      project.value = r as Project;
      go(2);
    } else if (action === "scan") go(2);
    if (r.message) toast(r.message);
    if (action === "save" && "secret" in args) {
      key.value = "";
      theme(form.value!.theme);
    }
    if (["setup", "undo_setup", "drop"].includes(action))
      form.value = undefined;
    await refresh();
  } catch (e) {
    if (action === "translate" || action === "batch" || action === "rules") {
      try {
        project.value = await request<Project>("project");
      } catch {}
    }
    if (!String(e).includes("已取消选择")) toast(String(e), true);
    await refresh().catch(() => {});
  } finally {
    window.clearInterval(timer);
    busy.value = undefined;
  }
}
function save(clear = false) {
  if (
    !form.value ||
    !Number.isFinite(form.value.timeout) ||
    form.value.timeout < 10 ||
    form.value.timeout > 600
  )
    return toast("超时需为 10 到 600 秒", true);
  act("save", { config: form.value, secret: key.value, clear });
}
function toggleTheme() {
  if (!s.value || !form.value || busy.value) return;
  const target = dark.value ? "light" : "dark";
  form.value.theme = target;
  act("save", { config: { ...s.value.config, theme: target } });
}
function command() {
  dialog.value = "search";
  search.value = "";
  nextTick(() => searchEl.value?.focus());
}
function hot(e: KeyboardEvent) {
  if (e.ctrlKey && e.key.toLowerCase() === "k") {
    e.preventDefault();
    command();
  }
  if (e.key === "Escape") dialog.value = "";
}
function time(at: number) {
  return new Date(at * 1000).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}
function copy() {
  navigator.clipboard.writeText(s.value!.steam).then(
    () => toast("已复制 Steam 启动项"),
    () => toast("请手动选中启动项复制", true),
  );
}
onMounted(() => {
  refresh()
    .then(() => nextTick())
    .then(() => request("ready"))
    .then(() => {
      if (
        s.value?.config.auto_check &&
        s.value.config.update_feed &&
        !s.value.pendingVersion
      )
        act("check_update");
    })
    .catch((e) => toast(String(e), true));
  watchDrop = window.setInterval(async () => {
    if (dialog.value || busy.value) return;
    try {
      const v = await dropped();
      if (!v?.token || lastDrop === v.token || dialog.value || busy.value)
        return;
      lastDrop = v.token;
      if (v.kind === "不支持的格式")
        return toast("支持游戏目录、汉化包、原文 JSON 和字体", true);
      pending.value = () => act("drop", { token: v.token }, true);
      dialog.value = v.kind + " · " + v.path;
    } catch {}
  }, 600);
  window.addEventListener("keydown", hot);
});
onBeforeUnmount(() => {
  clearInterval(watchDrop);
  clearInterval(timer);
  window.removeEventListener("keydown", hot);
});
watch(
  () => form.value?.theme,
  (v) => v && theme(v),
);
</script>
<template>
  <aside>
    <header>
      <svg viewBox="0 0 40 40" width="32" height="32">
        <rect width="40" height="40" rx="10" fill="currentColor" />
        <path
          d="M10 31V10L30 30V9"
          stroke="var(--side)"
          stroke-width="4"
          fill="none"
        /></svg
      >LCTA <span>Neo</span>
    </header>
    <button class="search" @click="command">
      <Search />搜索<kbd>Ctrl K</kbd>
    </button>
    <nav>
      <template v-for="([title, icon], i) in nav" :key="title"
        ><div v-if="i === 6" class="grow"></div>
        <small v-if="i === 0 || i === 4">{{
          i === 0 ? "工作区" : "管理"
        }}</small>
        <button
          v-if="i !== 5"
          :class="{ on: i === page || (page === 5 && i === 7) }"
          @click="go(i)"
        >
          <component :is="icon" />{{ title
          }}<i v-if="busy && i === 6"></i></button
      ></template>
    </nav>
    <footer><span>NEO</span> v{{ s?.version }}</footer>
  </aside>
  <main v-if="s && form">
    <div class="content">
      <div class="crumb">
        <span>LCTA Neo</span><ChevronRight />{{ nav[page][0] }}
        <div class="grow"></div>
        <button
          class="text"
          :disabled="!!busy"
          title="切换主题并保存"
          @click="toggleTheme"
        >
          <Sun v-if="dark" /><Moon v-else />
        </button>
        <button class="text" title="刷新" :disabled="!!busy" @click="refresh">
          <RefreshCcw />
        </button>
      </div>
      <template v-if="page === 0">
        <div class="hero">
          <Skyline />
          <div class="fade"></div>
          <div class="heroText">
            <div class="eyebrow">
              <i></i>{{ s.valid ? "游戏已就绪" : "待完成设置" }}
            </div>
            <h1>Limbus Company</h1>
            <p>
              {{
                s.valid
                  ? (s.active || "尚未选择汉化") + "　/　" + sourceName
                  : "选择游戏安装目录，开始配置汉化。"
              }}
            </p>
            <button class="launch" @click="s.valid ? act('launch') : go(7)">
              <Play v-if="s.valid" fill="currentColor" /><FolderOpen v-else />{{
                s.valid ? "启动游戏" : "选择游戏目录"
              }}
            </button>
          </div>
        </div>
        <section
          v-if="s.valid && (!s.config.configured || s.canUndo)"
          class="card bar setup"
        >
          <div class="grow">
            <b>{{ s.canUndo ? "已启用推荐配置" : "已识别游戏目录" }}</b>
            <p class="wrap">{{ s.config.game }}</p>
          </div>
          <button v-if="s.canUndo" @click="act('undo_setup')">
            撤销推荐配置
          </button>
          <template v-else
            ><button @click="go(1)">自己选择</button
            ><button class="primary" @click="act('setup')">
              一键启用 LCTAAU
            </button></template
          >
        </section>
        <h2>快捷操作</h2>
        <div class="quick">
          <button
            v-for="[title, ic, desc, a] in shortcuts"
            :key="title"
            class="card"
            @click="typeof a === 'number' ? go(a) : act(a)"
          >
            <div class="bar"><component :is="ic" /><ArrowUpRight /></div>
            <b>{{ title }}</b>
            <p>{{ desc }}</p>
          </button>
        </div>
        <div class="cols">
          <section>
            <h2>环境状态</h2>
            <div class="card rows">
              <button
                v-for="[label, v, k] in checks"
                :key="label"
                @click="go(k)"
              >
                <span>{{ label }}</span
                ><small class="trim">{{ v }}</small
                ><ChevronRight />
              </button>
            </div>
          </section>
          <section>
            <h2>
              最近活动
              <button class="text" @click="go(6)">
                查看全部<ArrowRight />
              </button>
            </h2>
            <div class="card rows">
              <div v-if="!s.history.length" class="blank">
                <History />
                <p>完成的任务会显示在这里</p>
              </div>
              <button v-for="t in s.history.slice(0, 3)" @click="go(6)">
                <Check v-if="t.ok" /><CircleAlert v-else />{{
                  titles[t.name as Action]
                }}<small>{{ time(t.at) }}</small>
              </button>
            </div>
          </section>
        </div></template
      >
      <template v-if="page === 1"
        ><div class="bar">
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
            :disabled="!!busy"
            :aria-pressed="s.config.source === id"
            @click="selectSource(id)"
          >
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
          {{ s.coverage.reference }} · 保留原文 {{ s.coverage.original }} · 歧义
          {{ s.coverage.ambiguous }}
        </p>
        <h2>字体</h2>
        <section class="card bar fontChoice">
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
        <h2>本地库</h2>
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
        :status="s"
        :busy="!!busy"
        :project="project"
        @act="act"
        @settings="go(7)"
      />
      <template v-if="page === 3">
        <div class="bar">
          <h1>文本增强</h1>
          <button @click="go(4)">启动器设置<ArrowRight /></button>
        </div>
        <p>保留原语言包。保存后用于后续部署，也可以直接生成并启用增强副本。</p>
        <h2>技能排版</h2>
        <section class="card rows">
          <label class="line"
            ><span class="grow">紧凑技能标点</span
            ><input type="checkbox" class="switch" v-model="form.spacing"
          /></label>
          <label class="line"
            ><span class="grow">技能数字加粗</span
            ><input type="checkbox" class="switch" v-model="form.highlight"
          /></label>
          <div class="line">
            <small>预览</small
            ><span
              >命中时，施加 <strong v-if="form.highlight">3</strong
              ><template v-else>3</template> 层震颤{{
                form.spacing ? "(每回合1次)" : "（每回合1次）"
              }}</span
            >
          </div>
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
        <div class="bar">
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
        ><div class="bar">
          <h1>启动器</h1>
          <button class="primary" @click="act('launch')">
            <Play />启动游戏
          </button>
        </div>
        <h2>工作模式</h2>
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
        <button class="primary" @click="save()">保存启动配置</button>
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
        </section></template
      >
      <template v-if="page === 5"
        ><h1>工具</h1>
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
              >{{ s.bundles.source }} · {{ time(s.bundles.time / 1000) }}</small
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
          <div class="line" v-for="[a, ic, title, desc] of tools">
            <component :is="ic" />
            <div class="grow">
              <b>{{ title }}</b>
              <p>{{ desc }}</p>
            </div>
            <button @click="act(a, { id: 'notice' })">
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
          <button @click="act('folder', { id: 'repacked' })">重打包目录</button>
          <button @click="act('folder', { id: 'extract' })">提取目录</button
          ><button @click="act('folder', { id: 'logs' })">诊断目录</button>
        </div></template
      >
      <template v-if="page === 6"
        ><h1>任务中心</h1>
        <section class="card rows">
          <div class="line" v-if="!s.history.length">暂无历史记录</div>
          <div class="line" v-for="t of s.history">
            <Check v-if="t.ok" /><CircleAlert v-else />
            <div class="grow wrap">
              <b>{{ titles[t.name as Action] }}</b>
              <p>{{ t.message }}</p>
            </div>
            <small>{{ time(t.at) }}</small>
          </div>
        </section></template
      >
      <template v-if="page === 7"
        ><div class="bar">
          <h1>设置</h1>
          <button class="primary" @click="save()"><Check />保存设置</button>
        </div>
        <h2>通用</h2>
        <section class="card settings">
          <label
            >游戏目录
            <div class="bar">
              <input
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
              <input readonly :value="s.root" /><button @click="act('folder')">
                打开
              </button>
            </div></label
          >
        </section>
        <div class="bar">
          <button @click="go(5)"><Wrench />资源与其他工具<ArrowRight /></button>
        </div>
        <h2>翻译服务</h2>
        <section class="card settings">
          <label
            >API 地址<input
              v-model.trim="form.endpoint"
              placeholder="https://api.openai.com/v1"
          /></label>
          <label
            >模型名称<input
              v-model.trim="form.model"
              placeholder="填写服务商提供的模型 ID"
          /></label>
          <label
            >API Key
            <div class="bar">
              <input
                type="password"
                autocomplete="off"
                v-model="key"
                :placeholder="
                  s.hasKey ? '已加密保存，留空保持原值' : '本地服务可留空'
                "
              /><button v-if="s.hasKey" @click="save(true)">清除</button>
            </div></label
          >
          <label
            >翻译模式<select v-model="form.mode">
              <option value="quick">快速 · 单轮翻译</option>
              <option value="standard">标准 · 问题复核</option>
              <option value="quality">精校 · 全量二次审校</option>
            </select></label
          >
          <label
            >并发上限<input
              type="number"
              min="1"
              max="128"
              v-model.number="form.concurrency"
          /></label>
          <details>
            <summary>限流、计费与高级选项</summary>
            <label
              >每分钟请求数<input
                type="number"
                min="0"
                v-model.number="form.rpm"
            /></label>
            <label
              >每分钟 Token<input
                type="number"
                min="0"
                v-model.number="form.tpm"
            /></label>
            <p>填 0 不设限。Token 按输入和预计输出预留，收到用量后校正。</p>
            <label
              >默认原文<select v-model="form.lang">
                <option value="kr">韩国语</option>
                <option value="jp">日语</option>
                <option value="en">英语</option>
              </select></label
            >
            <label
              >输入单价<input
                v-model.number="form.input_rate"
                type="number"
                min="0"
                step="0.01"
            /></label>
            <label
              >输出单价<input
                v-model.number="form.output_rate"
                type="number"
                min="0"
                step="0.01"
            /></label>
            <p>
              按每百万
              Token、同一币种填写，单价均大于零时估算费用。以供应商账单为准。
            </p>
            <label
              >请求超时（秒）<input
                v-model.number="form.timeout"
                type="number"
                min="10"
                max="600"
            /></label>
            <label
              >按文体整理标点<input
                type="checkbox"
                class="switch"
                v-model="form.short"
            /></label>
          </details>
        </section>
        <p>
          OpenAI 兼容接口 · 当前翻译记忆 {{ s.memory }} 条 · 密钥仅在当前
          Windows 用户下可解密。
        </p>
        <h2>存储管理</h2>
        <section class="card rows">
          <label class="line"
            ><div class="grow">
              <b>优选 CDN 节点</b>
              <p>用于下载游戏资源和三语原文，不写入系统 hosts。</p>
            </div>
            <input class="switch" type="checkbox" v-model="form.optimize_cdn"
          /></label>
          <div class="line">
            <div class="grow wrap">
              <b>Unity 游戏缓存</b>
              <p>{{ s.location || "未找到缓存路径" }}</p>
            </div>
            <button v-if="s.moved" @click="act('return_cache')">迁回原盘</button
            ><button v-else @click="act('migrate')">迁移缓存</button>
          </div>
        </section>
        <div class="bar">
          <button @click="act('clear_cache')">清理下载与提取缓存</button
          ><button @click="act('folder', { id: 'packages' })">
            打开汉化库
          </button>
        </div>
        <h2>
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
          保存设置后生效。仅接收本项目签名的更新。离线导入时，清单与新版 EXE
          应放在同一文件夹。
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
        <h2>关于</h2>
        <p>
          LCTA Neo {{ s.version }} · 独立社区项目。零协会译文由 Localize Limbus
          Company 按 CC BY-NC-SA 4.0 发布。
        </p></template
      >
    </div>
  </main>
  <main v-else class="blank">
    <LoaderCircle class="spin" />
    <p>正在读取本地数据</p>
  </main>
  <div class="status" v-if="busy">
    <LoaderCircle class="spin" />
    <div class="grow">
      <b>{{ stage }}</b>
      <p v-if="stats">
        {{ stats.speed.toFixed(1) }} 条/秒 ·
        {{ stats.eta == null ? "估算中" : "当前队列约 " + stats.eta + " 秒" }}
      </p>
      <progress v-if="percent" :value="percent" max="100" />
    </div>
    <button
      v-if="
        [
          'bundles',
          'bundle_scan',
          'repack',
          'check_update',
          'fetch',
          'setup',
          'migrate',
          'return_cache',
          'enhance',
          'sync_presets',
          'mobile',
          'translate',
          'notice_sync',
          'batch',
          'scan',
          'preload',
          'network',
          'import',
          'install',
          'drop',
          'rules',
        ].includes(busy)
      "
      @click="task(true)"
    >
      取消
    </button>
  </div>
  <div class="status" :class="{ error }" v-if="note" role="status">
    <CircleAlert v-if="error" /><Check v-else /><span class="wrap grow">{{
      note
    }}</span
    ><button class="text" @click="note = ''"><X /></button>
  </div>
  <div v-if="dialog" class="scrim" @click.self="dialog = ''">
    <section class="modal card" role="dialog">
      <template v-if="dialog === 'search'"
        ><input
          ref="searchEl"
          v-model="search"
          placeholder="搜索页面和操作"
          @keydown.enter="found[0]?.run()"
        />
        <div class="results">
          <button v-for="r in found" @click="r.run()">
            {{ r.n }}<ArrowRight />
          </button>
          <p v-if="!found.length">没有匹配的结果</p>
        </div></template
      >
      <template v-else
        ><h2>确认操作</h2>
        <p class="wrap">{{ dialog }}</p>
        <div class="bar end">
          <button @click="dialog = ''">取消</button
          ><button class="primary" @click="pending?.()">继续</button>
        </div></template
      >
    </section>
  </div>
</template>
