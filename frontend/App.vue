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
  Gem,
  Gamepad2,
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
import { usePreferences } from "./preferences";
import Modal from "./Modal.vue";
import TitleBar from "./TitleBar.vue";
import Packages from "./Packages.vue";
import Enhance from "./Enhance.vue";
import LaunchSettings from "./LaunchSettings.vue";
import CdnSettings from "./CdnSettings.vue";
import { current, defaultStyle } from "./bridge";
import "./workflow.css";
import loadingLicense from "../src-tauri/resources/llc/LICENSE?raw";
import Skyline from "./Skyline.vue";
import Workbench from "./Workbench.vue";
import Providers from "./Providers.vue";
import MirrorPage from "./mirror/MirrorPage.vue";
import GameEnhancementPage from "./game-enhancement/GameEnhancementPage.vue";
const mirrorPage = ref<InstanceType<typeof MirrorPage>>();
const enhancementPage = ref<InstanceType<typeof GameEnhancementPage>>();
const nav = [
  ["首页", Home],
  ["汉化管理", Package],
  ["翻译工作台", Languages],
  ["文本增强", SlidersHorizontal],
  ["启动器", Play],
  ["镜之种", Gem],
  ["游戏增强", Gamepad2],
  ["任务中心", History],
  ["设置", Settings],
  ["工具", Wrench],
] as const;
const gamePage = 6,
  historyPage = 7,
  settingsPage = 8,
  toolsPage = 9;
const page = ref<number>(location.hash === "#mirror" ? 5 : 0),
  s = ref<Status>(),
  form = ref<Config>(),
  project = ref<Project>(),
  managing = ref(false);
const busy = ref<Action>(),
  stage = ref(""),
  percent = ref(0),
  dialog = ref(""),
  note = ref(""),
  error = ref(false),
  dark = ref(true),
  pending = ref<() => void>();
const stats = ref<Stats>();
const sourceName = computed(
  () =>
    ({
      au: "LCTAAU",
      llc: "零协会",
      ourplay: "OurPlay",
      fun: "OurPlay 趣味",
      local: "本地包",
    })[s.value?.config.source || "au"] || "本地包",
);
const shortcuts = [
  ["获取汉化", Download, "选择来源与字体", 1],
  ["翻译文本", Languages, "打开工作台", 2],
  ["预下载原文", FileJson, "韩 · 英 · 日", "preload"],
  ["文本增强", Layers3, "技能与气泡样式", 3],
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
    "按官方清单更新游戏目录中的韩、英、日原文及公共文件，供游戏和翻译工作台共用。",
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
      ["游戏目录", s.value?.valid ? "已识别" : "需要配置", settingsPage],
      ["当前语言", s.value ? current(s.value) : "未选用", 1],
      ["模型服务", s.value?.config.model || "未配置", settingsPage],
    ] as const,
);
const confirm: Partial<Record<Action, string>> = {
  cdn_cf: "首次使用会获取并校验 CloudflareSpeedTest，下载测速会消耗流量。",
  cdn_front:
    "将通过系统 DNS、阿里和 DNSPod 查询游戏 API 地址并进行多轮直连测试。",
  cdn_all:
    "将获取并校验 CloudflareSpeedTest，测速会消耗流量。游戏 API 优选会使用系统 DNS、阿里和 DNSPod。",
  cdn_apply:
    "将优选结果写入系统 hosts 的受管区块，影响游戏和其他程序。Windows 可能要求管理员授权。",
  cdn_remove:
    "移除新旧工具的 CDN 受管区块并清空优选结果。保留其他 hosts 记录。若启用了启动前自动写入，下次启动会再次优选。",
  bundles:
    "请先退出游戏。补齐缺少的资源包和游戏目录中的官方原文。按需下载整份语种压缩包，流量以实际下载量为准。保留当前汉化。",
  prepare_now:
    "请先退出游戏。将补齐资源包并同步官方原文到游戏目录，可能消耗下载流量。保留当前汉化。",
  preload:
    "请先退出游戏。将按需下载语种压缩包，仅替换游戏目录中缺失或变化的官方原文和公共文件，不改动汉化包。",
  repack: "请只选择来自可信游戏资源、包含 neo-assets.json 的提取文件夹。",
  clear_cache:
    "将移除下载缓存、未完成的断点、旧版原文缓存和已提取的 Unity 文件（包括编辑过的副本）。游戏原文、已安装的汉化、译稿和备份都会保留。",
  batch:
    "将替换当前工作台草稿。批量翻译会把所选文件的缺失文本和必要上下文发给模型，可能产生费用。通过检查的文件会保存到输出目录。",
  steam:
    "请先退出 Steam。将备份最近使用账号的原启动选项，并写入当前 Neo 命令。",
  steam_restore: "请先退出 Steam。将恢复 Neo 写入前的启动选项。",
  notice_sync: "从 notice.lcta.top 下载并应用已缓存公告的中文译文。",
  notice_restore: "将还原由 Neo 写入的本地公告。",
  demo: "打开示例将替换当前工作台的草稿。已导出文件和已保存的翻译记忆不受影响。",
  install: "切换到已生成的补译包，并暂停自动更新汉化。原包保留，随时可以切回。",
  change: "将备份原配置并切换语言包，同时暂停自动更新汉化。",
  remove: "备份后卸载所选 Neo 语言包。",
  restore: "将游戏语言设置恢复至上一次操作前。",
  translate:
    "会向设置中的模型服务发送选中文本、相关上下文及命中术语，可能产生费用。",
  launch: "将按启动器配置准备资源并运行游戏。",
  fetch: "下载后自动校验、安装并启用，保留原包和配置备份。",
  setup:
    "将下载并启用 LCTAAU 完整预翻译包，沿用已选字体。不会修改 Steam 启动项，可以在首页撤销。",
  undo_setup: "将恢复之前的游戏语言和汉化来源，保留下载的包。",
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
function providerLock(value: boolean) {
  if (value) busy.value = "provider";
  else if (busy.value === "provider") busy.value = undefined;
}
function serviceSettings() {
  go(settingsPage);
  nextTick(() =>
    document.querySelector("#services")?.scrollIntoView({ block: "start" }),
  );
}
function go(i: number) {
  if (busy.value === "provider") return;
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
function refreshCurrentPage() {
  if (page.value === 5) return mirrorPage.value?.refresh();
  if (page.value === gamePage) return enhancementPage.value?.refresh();
  return refresh();
}
async function refresh() {
  const latest = await request<Status>("snapshot");
  s.value = {
    ...latest,
    config: {
      ...latest.config,
      style: { ...defaultStyle(), ...latest.config.style },
    },
  };
  if (!form.value) {
    form.value = {
      ...s.value.config,
      style: { ...defaultStyle(), ...s.value.config.style },
    };
    theme(form.value.theme);
  }
}
const { flush, applying, failure } = usePreferences(
  form,
  s,
  busy,
  refresh,
  () => {
    project.value = undefined;
  },
  toast,
  () => enhancementPage.value?.beforeClose(),
);
async function act(
  action: Action,
  args: Record<string, unknown> = {},
  yes = false,
) {
  if (busy.value) return toast("请等待当前操作结束", true);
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
      (backups?.length ? "（故障时依次转交 " + backups.join(" → ") + "）" : "");
    pending.value = () => act(action, args, true);
    dialog.value =
      (action === "change" || action === "remove"
        ? String(args.label || args.id) + " · " + confirm[action]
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
              " 发送原文、相关上下文和术语，可能产生费用。通过校验后自动导出，增量任务将生成完整汉化包。"
            : "打开所选条目并保留上一份草稿。"
          : action === "translate"
            ? "将向 " + target + " 发送选中文本、术语和上下文，可能产生费用。"
            : action === "fetch"
              ? String(args.label || sourceName.value) + " · " + confirm[action]
              : confirm[action]) +
      (args.files ? " 文件数 " + (args.files as string[]).length : "") +
      (["cdn_cf", "cdn_front", "cdn_all"].includes(action) &&
      form.value?.cdn_auto_apply
        ? " 已开启自动写入，成功的结果会应用到系统 hosts。"
        : "");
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
    if (action !== "choose" && !(await flush())) return;
    const r = await request<{ path?: string; message?: string; file?: string }>(
      action,
      args,
    );
    if (action === "choose" && r.path && form.value) {
      form.value.game = r.path;
      await flush();
      return;
    }
    if (
      [
        "change",
        "restore",
        "install",
        "setup",
        "undo_setup",
        "fetch",
        "mobile",
        "import",
        "scan",
      ].includes(action)
    )
      project.value = undefined;
    if (r.file) {
      project.value = r as Project;
      go(2);
    } else if (action === "scan") go(2);
    if (r.message) toast(r.message);
    await refresh();
    if (
      form.value &&
      s.value &&
      [
        "setup",
        "undo_setup",
        "drop",
        "fetch",
        "import",
        "mobile",
        "change",
        "restore",
        "install",
      ].includes(action)
    ) {
      const now = s.value.config;
      Object.assign(form.value, {
        game: now.game,
        source: now.source,
        auto_update: now.auto_update,
        configured: now.configured,
      });
    }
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
function toggleTheme() {
  if (!s.value || !form.value || busy.value) return;
  const target = dark.value ? "light" : "dark";
  form.value.theme = target;
}
const updateVersion = ref<string>();
const updateError = ref("");
const showUpdate = computed(
  () =>
    !!updateVersion.value &&
    !applying.value &&
    !managing.value &&
    !dialog.value &&
    (!busy.value ||
      busy.value === "apply_update" ||
      busy.value === "skip_update"),
);
async function chooseUpdate(action: "apply_update" | "skip_update") {
  if (busy.value || !updateVersion.value) return;
  busy.value = action;
  updateError.value = "";
  try {
    if (action === "apply_update" && !(await flush())) {
      updateError.value = "请先忽略本次更新并检查设置。";
      return;
    }
    await request(action, { id: updateVersion.value });
    updateVersion.value = undefined;
  } catch (e) {
    updateError.value = String(e);
  } finally {
    busy.value = undefined;
  }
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
    .then(() => request<{ updateVersion?: string } | null>("ready"))
    .then((r) => {
      updateVersion.value = r?.updateVersion;
    })
    .catch((e) => toast(String(e), true));
  watchDrop = window.setInterval(async () => {
    if (managing.value || dialog.value || busy.value || showUpdate.value)
      return;
    try {
      const v = await dropped();
      if (
        !v?.token ||
        lastDrop === v.token ||
        showUpdate.value ||
        managing.value ||
        dialog.value ||
        busy.value
      )
        return;
      lastDrop = v.token;
      if (v.kind === "不支持的格式")
        return toast("支持游戏目录、汉化包、原文 JSON 和字体", true);
      pending.value = () => act("drop", { token: v.token }, true);
      dialog.value =
        v.kind +
        " · " +
        (v.path.split(/[\\/]/).pop() || "所选文件") +
        (v.kind.includes("汉化") ? "，将自动安装并启用。" : "");
    } catch {}
  }, 600);
});
onBeforeUnmount(() => {
  clearInterval(watchDrop);
  clearInterval(timer);
});
watch(
  () => form.value?.theme,
  (v) => v && theme(v),
);
</script>
<template>
  <TitleBar>
    <div class="brand">
      <svg viewBox="0 0 40 40" width="27" height="27">
        <rect width="40" height="40" rx="10" fill="currentColor" />
        <path
          d="M10 31V10L30 30V9"
          stroke="var(--side)"
          stroke-width="4"
          fill="none"
        /></svg
      >LCTA <span>Neo</span>
    </div>
    <div class="crumb">
      <span>LCTA Neo</span><ChevronRight />{{ nav[page][0] }}
    </div>
    <div v-if="s && form" class="title-actions">
      <button
        class="text"
        :disabled="!!busy"
        title="切换主题"
        @click="toggleTheme"
      >
        <Sun v-if="dark" /><Moon v-else />
      </button>
      <button
        class="text"
        title="刷新"
        :disabled="!!busy"
        @click="refreshCurrentPage"
      >
        <RefreshCcw />
      </button>
    </div>
  </TitleBar>
  <aside :inert="showUpdate">
    <nav>
      <template v-for="([title, icon], i) in nav" :key="title"
        ><div v-if="i === historyPage" class="grow"></div>
        <small v-if="i === 0 || i === 4">{{
          i === 0 ? "工作区" : "管理"
        }}</small>
        <button
          v-if="i !== toolsPage"
          :class="{
            on: i === page || (page === toolsPage && i === settingsPage),
          }"
          @click="go(i)"
        >
          <component :is="icon" />{{ title
          }}<i v-if="busy && i === historyPage"></i></button
      ></template>
    </nav>
    <footer><span>NEO</span> v{{ s?.version }}</footer>
  </aside>
  <main v-if="s && form" :inert="showUpdate">
    <KeepAlive>
      <MirrorPage v-if="page === 5" ref="mirrorPage" :dark="dark" />
      <GameEnhancementPage
        v-else-if="page === gamePage"
        ref="enhancementPage"
        @settings="go(settingsPage)"
        @modal="managing = $event"
      />
    </KeepAlive>
    <div v-if="page !== 5 && page !== gamePage" class="content">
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
              {{ s.valid ? current(s) : "选择游戏安装目录，开始配置汉化。" }}
            </p>
            <button
              class="launch"
              @click="s.valid ? act('launch') : go(settingsPage)"
            >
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
            <p>
              {{
                s.canUndo
                  ? "可以在启动器设置预下载与 Steam 联动。"
                  : "推荐配置会自动下载并启用 LCTAAU。"
              }}
            </p>
          </div>
          <button v-if="s.canUndo" @click="go(4)">设置启动器</button>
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
              <button class="text" @click="go(historyPage)">
                查看全部<ArrowRight />
              </button>
            </h2>
            <div class="card rows">
              <div v-if="!s.history.length" class="blank">
                <History />
                <p>完成的任务会显示在这里</p>
              </div>
              <button
                v-for="t in s.history.slice(0, 3)"
                @click="go(historyPage)"
              >
                <Check v-if="t.ok" /><CircleAlert v-else />{{
                  titles[t.name as Action]
                }}<small>{{ time(t.at) }}</small>
              </button>
            </div>
          </section>
        </div></template
      >
      <Packages
        v-if="page === 1"
        :status="s"
        :busy="busy"
        @act="act"
        @modal="managing = $event"
        @settings="go(settingsPage)"
      />
      <Workbench
        @packages="go(1)"
        v-if="page === 2"
        :status="s"
        :busy="!!busy"
        :project="project"
        @act="act"
        @settings="serviceSettings"
        ><Providers
          compact
          :status="s"
          :busy="!!busy"
          @lock="providerLock"
          @modal="managing = $event"
          :refresh="refresh"
          @notify="toast"
          @settings="serviceSettings"
      /></Workbench>
      <Enhance
        v-if="page === 3"
        :status="s"
        :form="form"
        :applying="applying"
        :failure="failure"
        @packages="go(1)"
      />
      <LaunchSettings
        v-if="page === 4"
        :status="s"
        :form="form"
        :busy="!!busy"
        @copy="copy"
        @act="act"
      />
      <template v-if="page === toolsPage"
        ><h1>工具</h1>
        <section class="card">
          <div class="bar">
            <div class="grow">
              <b>全量游戏资源</b>
              <p>按官方清单检查 Unity 资源包和游戏原文，跳过内容相同的文件。</p>
            </div>
            <button @click="act('bundle_scan')"><Search />扫描资源</button>
            <button class="primary" @click="act('bundles')">
              <Download />预下载
            </button>
          </div>
          <div v-if="s.originals" class="bundleReport">
            <small>游戏原文 · {{ time(s.originals.time / 1000) }}</small>
            <p v-if="s.originals.error" role="alert">{{ s.originals.error }}</p>
            <p v-else>
              {{ s.originals.message }}
              <span v-if="s.originals.received">
                · 下载 {{ (s.originals.received / 1048576).toFixed(2) }} MiB
              </span>
            </p>
          </div>
          <div v-if="s.bundles" class="bundleReport">
            <small
              >{{ s.bundles.source
              }}{{ s.bundles.catalogReused ? "（版本未变）" : "" }} ·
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
            <p
              v-if="
                s.bundles.transfer?.received &&
                s.bundles.downloadMs &&
                s.bundles.elapsedMs
              "
            >
              接收 {{ (s.bundles.transfer.received / 1048576).toFixed(1) }} MiB
              　平均
              {{
                (
                  (s.bundles.transfer.received * 1000) /
                  s.bundles.downloadMs /
                  1048576
                ).toFixed(2)
              }}
              MiB/s　总耗时 {{ (s.bundles.elapsedMs / 1000).toFixed(1) }} 秒
              <br />峰值并发 {{ s.bundles.transfer.peak }}　分段完成
              {{ s.bundles.transfer.splits }} 个　重试
              {{ s.bundles.transfer.retries }} 次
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
        <CdnSettings :status="s" :form="form" :busy="!!busy" @act="act" />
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
      <template v-if="page === historyPage"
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
      <template v-if="page === settingsPage"
        ><div class="bar">
          <h1>设置</h1>
        </div>
        <h2>通用</h2>
        <section class="card settings">
          <label
            >游戏目录
            <div class="bar">
              <input
                v-model="form.game"
                @change="flush()"
                @keyup.enter="flush()"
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
          <button @click="go(toolsPage)">
            <Wrench />资源与其他工具<ArrowRight />
          </button>
        </div>
        <Providers
          :status="s"
          :busy="!!busy"
          @lock="providerLock"
          @modal="managing = $event"
          :refresh="refresh"
          @notify="toast"
        />
        <h2>翻译偏好</h2>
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
        <p>当前翻译记忆 {{ s.memory }} 条。翻译偏好将在下次翻译时使用。</p>
        <h2>存储管理</h2>
        <section class="card rows">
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
          <button @click="act('clear_cache')">清理下载与提取缓存</button>
        </div>
        <h2>关于</h2>
        <details class="attribution">
          <summary>加载提示 · Localize Limbus Company</summary>
          <pre class="wrap">{{ loadingLicense }}</pre>
        </details>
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
  <div class="status" v-if="busy && busy !== 'provider' && !showUpdate">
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
          'cdn_cf',
          'cdn_front',
          'cdn_all',
          'repack',
          'fetch',
          'setup',
          'migrate',
          'return_cache',
          'generate',
          'mobile',
          'translate',
          'notice_sync',
          'batch',
          'scan',
          'preload',
          'prepare_now',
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
  <Modal :open="showUpdate" title="发现新版本" locked plain>
    <h2>发现新版本 {{ updateVersion }}</h2>
    <p>
      当前版本 {{ s?.version }}。新版已下载并通过校验。安装会关闭并重启 LCTA
      Neo，请先保存正在编辑的译稿。
    </p>
    <p v-if="updateError" role="alert" class="wrap">{{ updateError }}</p>
    <div class="bar">
      <button
        class="text"
        :disabled="!!busy"
        @click="chooseUpdate('skip_update')"
      >
        不再提示该版本
      </button>
      <span class="grow"></span>
      <button autofocus :disabled="!!busy" @click="updateVersion = undefined">
        忽略
      </button>
      <button
        class="primary"
        :disabled="!!busy"
        @click="chooseUpdate('apply_update')"
      >
        {{ busy === "apply_update" ? "安装中…" : "安装" }}
      </button>
    </div>
  </Modal>
  <Modal :open="!!dialog" title="确认操作" plain @close="dialog = ''">
    <h2>确认操作</h2>
    <p class="wrap">{{ dialog }}</p>
    <div class="bar end">
      <button autofocus @click="dialog = ''">取消</button>
      <button class="primary" @click="pending?.()">继续</button>
    </div>
  </Modal>
</template>
