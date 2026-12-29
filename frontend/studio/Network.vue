<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  Undo2,
  Redo2,
  Cable,
  Split,
  Check,
  X,
  SquarePen,
  FileJson,
  FolderOpen,
  ChevronDown,
  Zap,
  Files,
  Route,
  BookOpen,
  Database,
  Plus,
  ShieldCheck,
  Download,
  Play,
  LoaderCircle,
  ArrowUpRight,
  FlaskConical,
  CircleAlert,
  SlidersHorizontal,
  LockKeyholeOpen,
  LockKeyhole,
  Activity,
  LayoutGrid,
} from "lucide-vue-next";
import { useWiring } from "./wiring";
import type { Action, Status, Profile, RouteChange } from "../bridge";
import type { Studio, Scope, Filter } from "./session";
import ProviderLogo from "../ProviderLogo.vue";
import ActivityLine from "./ActivityLine.vue";
import Incremental from "./Incremental.vue";
import Connections from "./Connections.vue";
import Monitor from "./Monitor.vue";
import { usePlayback, recordedRoutes, recordedTotal } from "./playback";
import BoardOptions from "./BoardOptions.vue";
import { useBoard, type CircuitCard } from "./board";
import "./network.css";
import "./board.css";
const props = defineProps<{
  studio: Studio;
  translationMode: string;
  status: Status;
  busy: boolean;
  scanning: boolean;
  commit: (change: RouteChange) => Promise<boolean>;
  completed: number;
  exportMessage: string;
  cancelling: boolean;
}>();
const emit = defineEmits<{
  act: [action: Action, args?: Record<string, unknown>];
  mode: [mode: string];
  edit: [scope?: Scope, filter?: Filter];
  panel: [open: boolean];
  wiring: [open: boolean];
  batch: [];
  routes: [id?: string];
  files: [];
  picker: [];
  create: [];
  cancel: [];
  settings: [];
  packages: [];
  usage: [];
}>();
const { project, totals, activity, rows, state, drafts } = props.studio;
const { example, play, stop, replaying } = usePlayback();
const job = computed(() => example.value ?? activity.value);
function preview() {
  if (props.busy) return;
  monitor.value = false;
  play();
}
function exitPreview() {
  monitor.value = false;
  stop();
}
watch(
  () => props.busy,
  (busy) => {
    if (busy && replaying.value) stop();
  },
);
const realCount = computed(() =>
  replaying.value ? recordedTotal : rows.value.length,
);
const langs = [
  ["kr", "韩文"],
  ["en", "英文"],
  ["jp", "日文"],
] as const;
const modes = [
  ["offline", "离线", "只用翻译记忆与本地规则"],
  ["quick", "快速", "单轮翻译，完成后检查结构"],
  ["standard", "标准", "仅对有问题的译文二次审校"],
  ["quality", "精校", "所有模型译文都经过二次审校"],
] as const;
const services = computed(() => props.status.services);
const patch = useWiring(
  computed(() => services.value?.accounts ?? []),
  props.commit,
);
const {
  active: wiring,
  order,
  roster,
  chosen,
  parallel: split,
  limit: capacity,
  note: wireNote,
  saving,
  cable,
} = patch;
function connect() {
  if (!services.value?.accounts.some((p) => p.model)) {
    emit("routes");
    return;
  }
  patch.start(
    lineup.value.map((p) => p.id),
    parallel.value,
  );
}
watch(wiring, (value) => {
  highlight.value = "";
  emit("wiring", value);
});
const primary = computed(() =>
  services.value?.accounts.find((p) => p.id === services.value?.active),
);
const backups = computed(
  () =>
    services.value?.backups
      ?.map((id) => services.value!.accounts.find((p) => p.id === id))
      .filter((p) => p && p.id !== primary.value?.id) ?? [],
);
const fallback = computed(
  () => !!(services.value?.fallback && backups.value.length),
);
const selected = computed(() => {
  const operation = job.value;
  if (operation?.running && operation.account)
    return props.translationMode || "standard";
  if (operation?.running && operation.action === "rules") return "offline";
  return !primary.value || state.offline
    ? "offline"
    : props.translationMode || "standard";
});
const choice = computed(() =>
  Math.max(
    0,
    modes.findIndex((m) => m[0] === selected.value),
  ),
);
const local = computed(() => !replaying.value && selected.value === "offline");
const canCancel = computed(() =>
  ["translate", "rules", "batch", "drop"].includes(job.value?.action ?? ""),
);
const trace = computed(() => job.value?.traffic);
const switched = computed(() => trace.value?.last);
const busyLink = computed(
  () =>
    !!job.value?.running &&
    [
      "rules",
      "translate",
      "batch",
      "demo",
      "project",
      "open",
      "previous",
      "drop",
    ].includes(job.value.action),
);
const onlineRun = computed(() => busyLink.value && !!job.value?.account);
const usingStandby = computed(() => !!(onlineRun.value && switched.value));
const highlight = ref("");
const urgent = computed(() => rows.value.length - props.completed);
const ratio = computed(() => props.completed / Math.max(1, rows.value.length));
const canExport = computed(
  () => !!project.value && !urgent.value && !project.value.sample,
);
const monitor = ref(false);
const parallel = computed(
  () => replaying.value || !!(services.value?.parallel && fallback.value),
);
const lineup = computed(() =>
  replaying.value
    ? recordedRoutes
    : [primary.value, ...(fallback.value ? backups.value : [])].filter(
        (p): p is Profile => !!p,
      ),
);
const totalLimit = computed(() =>
  parallel.value
    ? Math.min(
        4096,
        lineup.value.reduce((sum, p) => sum + p.concurrency, 0),
      )
    : primary.value?.concurrency || 0,
);
const currentNetwork = computed(() => {
  const network = trace.value?.network;
  if (!network || job.value?.running || replaying.value) return network;
  // Keep the last task in the monitor, but never paint old meters on a changed route.
  if (
    local.value ||
    network.parallel !== parallel.value ||
    network.lanes.some(
      (lane, i) =>
        lane.id !== lineup.value[i]?.id ||
        lane.model !== lineup.value[i]?.model,
    )
  )
    return;
  return network;
});
const liveLimit = computed(() => job.value?.stats?.limit || totalLimit.value);
const liveActive = computed(
  () =>
    currentNetwork.value?.lanes.reduce((n, l) => n + l.active, 0) ??
    job.value?.stats?.active ??
    0,
);
const tape = computed(() => currentNetwork.value?.tape ?? []);
const lastReturns = computed(() => new Map(tape.value.map((t) => [t.id, t])));
const widgets = computed<CircuitCard[]>(() => {
  if (wiring.value) {
    const hub: CircuitCard = {
      id: "hub",
      node: "hub",
      group: "hub",
      title: "翻译核心",
      subtitle: order.value.length + " 路 · " + capacity.value + " 并发",
      hint: "拖到模型上连接或断开",
      click: () => {},
    };
    return [
      hub,
      ...roster.value.map((p, i): CircuitCard => {
        const priority = order.value.indexOf(p.id);
        const active = priority >= 0;
        return {
          id: "account-" + p.id,
          node: "port" + i,
          group: "worker",
          account: p.id,
          title: p.name,
          subtitle: p.model + " · 并发 " + p.concurrency,
          brand: p.kind,
          active,
          missing: !active,
          hint: (active ? "断开 " : "连接 ") + p.name + " / " + p.model,
          badge: !active
            ? "未连接"
            : split.value && order.value.length > 1
              ? "并行 " + (priority + 1)
              : priority === 0
                ? "主模型"
                : "备用 " + priority,
          click: () => {},
        };
      }),
    ];
  }
  const cards: CircuitCard[] = langs.map(([code, label]) => ({
    id: code,
    node: code,
    group: "source",
    title: label,
    code: code.toUpperCase(),
    subtitle: replaying.value
      ? recordedTotal.toLocaleString() + " 条"
      : project.value
        ? totals.value[code]
          ? totals.value[code].toLocaleString() + " 条"
          : "未匹配"
        : "等待原文",
    hint: project.value ? "查看" + label + "条目" : "选择原文",
    missing: !replaying.value && !!project.value && !totals.value[code],
    click: () => visit(code),
  }));
  cards.push(
    {
      id: "terms",
      node: "terms",
      group: "context",
      title: "术语匹配",
      icon: BookOpen,
      subtitle: replaying.value
        ? "258 条命中"
        : project.value
          ? totals.value.terms + " 条命中"
          : "专名与标签",
      hint: "查看命中术语与标签的条目",
      click: () => visit("terms"),
    },
    {
      id: "hub",
      node: "hub",
      group: "hub",
      title: "翻译核心",
      subtitle: local.value
        ? "本地离线"
        : (parallel.value ? "并行" : "按序") +
          " · " +
          (onlineRun.value ? liveActive.value : totalLimit.value) +
          (onlineRun.value ? "/" + liveLimit.value : " 并发"),
      hint: "配置翻译线路",
      click: () => (busyLink.value ? (monitor.value = true) : emit("routes")),
    },
    {
      id: "memory",
      node: "memory",
      group: "context",
      title: "翻译记忆",
      icon: Database,
      subtitle: replaying.value
        ? "0 条复用"
        : project.value
          ? totals.value.memory + " 条复用"
          : (props.status.memory || 0).toLocaleString() + " 条记录",
      hint:
        "记忆库共 " + (props.status.memory || 0) + " 条，查看本文件命中条目",
      click: () => visit("memory"),
    },
    {
      id: "rules",
      node: "rules",
      group: "local",
      title: "离线规则",
      icon: Zap,
      active: local.value,
      subtitle: replaying.value
        ? "0 条 · 本地规则"
        : project.value
          ? totals.value.rules + " 条 · 句型与统一译名"
          : "技能句型与统一译名",
      hint: "查看本地规则处理的条目",
      badge: local.value ? "本地" : "优先",
      click: () => (project.value ? visit("rules") : pickMode("offline")),
    },
  );
  for (let i = 0; i < Math.max(2, lineup.value.length); i++) {
    const p = lineup.value[i];
    const node = i === 0 ? "primary" : i === 1 ? "backup" : "backup" + i;
    const lane = p
      ? currentNetwork.value?.lanes.find(
          (l) => l.id === p.id && l.model === p.model,
        )
      : undefined;
    const running =
      onlineRun.value &&
      !!p &&
      (lane
        ? lane.active > 0
        : !currentNetwork.value &&
          (usingStandby.value ? switched.value?.provider === p.id : !i));
    const role = parallel.value
      ? "并行 " + (i + 1)
      : i
        ? "备用 " + i
        : "主模型";
    const badge = lane?.disabled
      ? "已回退"
      : lane?.waiting && onlineRun.value
        ? "限流中"
        : running
          ? lane
            ? lane.active + " / " + lane.limit
            : "当前"
          : p
            ? role
            : !i
              ? "主模型"
              : "未连接";
    const title =
      p?.name ??
      (i
        ? "备用线路"
        : services.value?.accounts.length
          ? "选择主模型"
          : "连接模型");
    const last = lane ? lastReturns.value.get(lane.id) : undefined;
    cards.push({
      id: p ? "account-" + p.id : node,
      node,
      group: "worker",
      title,
      lane,
      subtitle: p?.model ?? (i ? "配置模型线路" : "添加供应商"),
      icon: i ? Route : Plus,
      brand: p?.kind,
      packet: onlineRun.value && plan.value.showText && last ? last : undefined,
      meter: lane
        ? Math.min(
            1,
            (onlineRun.value ? lane.active : lane.peak) /
              Math.max(1, lane.limit),
          )
        : undefined,
      missing: !p,
      active: onlineRun.value
        ? running
        : !!p && !local.value && (!i || parallel.value),
      hint: p
        ? title +
          " / " +
          p.model +
          " · 并发上限 " +
          p.concurrency +
          (last && plan.value.showText ? " · 最近回传 " + last.text : "")
        : i
          ? "配置模型线路"
          : "连接模型",
      badge,
      click: () =>
        busyLink.value
          ? (monitor.value = true)
          : i
            ? emit("routes", p?.id)
            : model(),
    });
  }
  cards.push(
    {
      id: "check",
      node: "check",
      group: "result",
      title: "结构检查",
      icon: onlineRun.value
        ? LoaderCircle
        : urgent.value && !replaying.value
          ? CircleAlert
          : ShieldCheck,
      subtitle:
        replaying.value && !onlineRun.value
          ? "全部通过"
          : onlineRun.value && job.value?.stats
            ? "已处理 " + job.value.stats.completed + " 条"
            : project.value
              ? urgent.value
                ? urgent.value + " 条待处理"
                : "全部通过"
              : "数值与格式",
      meter:
        onlineRun.value || replaying.value
          ? (job.value?.percent ?? 0) / 100
          : project.value
            ? ratio.value
            : undefined,
      hint: props.exportMessage,
      click: () =>
        project.value
          ? emit("edit", undefined, urgent.value ? "pending" : "all")
          : emit("files"),
    },
    {
      id: "draft",
      node: "draft",
      group: "result",
      title: "中文译稿",
      icon: SquarePen,
      subtitle: replaying.value
        ? (job.value?.stats?.completed || 0) + " / " + realCount.value + " 条"
        : onlineRun.value && trace.value?.replies
          ? "已收到 " + trace.value.replies + " 批"
          : project.value
            ? drafts.size
              ? drafts.size + " 条未保存"
              : props.completed + " / " + rows.value.length + " 条"
            : "等待处理",
      hint: "打开校对编辑器",
      click: () => (project.value ? emit("edit") : emit("files")),
    },
  );
  return cards;
});
const transient = computed(() => replaying.value || wiring.value);
const board = useBoard(
  widgets,
  transient,
  wiring,
  () => (monitor.value = true),
);
watch([monitor, board.configuring, wiring], ([details, options, wires]) =>
  emit("panel", details || options || wires),
);
const {
  plan,
  size,
  visible,
  configure,
  persist,
  custom,
  arrange,
  height,
  geometries,
  compact,
  transform,
  dragging,
  down,
  move,
  finish,
  click,
  nudge,
  restore,
  canUndo,
  canRedo,
} = board;
const workers = computed(() =>
  widgets.value
    .filter((c) => c.group === "worker" && (!wiring.value || c.active))
    .map((c) => ({
      node: c.node,
      id: c.lane?.id ?? "",
      color: custom(c.id).accent,
      lane: c.lane,
    })),
);
const connected = computed(() => {
  if (wiring.value) return ["hub", ...workers.value.map((w) => w.node)];
  const nodes = ["hub", "terms", "memory", "check", "draft", "feed", "rules"];
  for (const [lang] of langs)
    if (replaying.value || !project.value || totals.value[lang])
      nodes.push(lang);
  for (const worker of widgets.value) {
    if (
      worker.group === "worker" &&
      !worker.missing &&
      (onlineRun.value ? worker.active : !local.value)
    )
      nodes.push(worker.node);
  }
  return nodes;
});
const flows = computed(() => {
  const nodes = ["hub", "check", "draft", "feed"];
  for (const [language] of langs)
    if (replaying.value || totals.value[language]) nodes.push(language);
  if (replaying.value || totals.value.terms || trace.value?.terms)
    nodes.push("terms");
  if (!replaying.value && (trace.value?.memory || totals.value.memory))
    nodes.push("memory");
  if (
    job.value?.action === "rules" ||
    trace.value?.rules ||
    (!trace.value && totals.value.rules)
  )
    nodes.push("rules");
  for (const worker of workers.value) {
    if (
      worker.lane &&
      (onlineRun.value ? worker.lane.active : worker.lane.requests)
    )
      nodes.push(worker.node);
  }
  if (!currentNetwork.value && trace.value?.requests)
    nodes.push(switched.value ? "backup" : "primary");
  return nodes;
});
function toggleLock() {
  plan.value.locked = !plan.value.locked;
  persist();
}
const canResume = computed(() => !project.value && props.status.project);
function pickMode(mode: string) {
  if (mode !== "offline" && !primary.value) {
    if (services.value?.accounts.length) emit("routes");
    else emit("create");
    return;
  }
  emit("mode", mode);
}
function visit(scope: Scope) {
  if (!project.value) return emit("files");
  emit("edit", scope);
}
function point(e: Event) {
  highlight.value =
    (e.target as HTMLElement)?.closest<HTMLElement>("[data-node]")?.dataset
      .node || "";
}
function task() {
  if (!project.value) {
    emit("act", canResume.value ? "project" : "open");
  } else if (urgent.value === 0) emit("edit");
  else emit("act", local.value ? "rules" : "translate");
}
function model() {
  if (primary.value) emit("picker");
  else if (services.value?.accounts.length) emit("routes");
  else emit("create");
}
</script>
<template>
  <section class="routing-workspace" :class="{ patching: wiring }">
    <div class="network-heading bar">
      <h1>翻译工作台</h1>
      <span class="grow" />
      <template v-if="wiring">
        <button :disabled="saving" @click="patch.close"><X />取消</button>
        <button
          class="primary"
          :disabled="!order.length || busy || saving"
          @click="patch.save"
        >
          <Check />应用接线
        </button>
      </template>
      <template v-else>
        <button
          class="text monitor-link"
          aria-label="并发监视器"
          title="并发监视器"
          @click="monitor = true"
        >
          <Activity /><span>并发监视器</span>
        </button>
        <button
          v-if="!replaying"
          class="text configure"
          title="自定义卡片与布局"
          aria-label="自定义画布"
          @click="configure('hub')"
        >
          <SlidersHorizontal /><span>自定义画布</span>
        </button>
        <button v-if="replaying" class="secondary" @click="exitPreview">
          退出回放
        </button>
        <template v-else>
          <button
            class="text wire-mode"
            :disabled="busy"
            title="在画布上连接或断开模型"
            aria-label="画布接线"
            @click="connect"
          >
            <Cable />接线
          </button>
          <button class="text" :disabled="busy" @click="emit('routes')">
            <Route />配置路由
          </button>
          <button @click="emit('batch')"><Files />批量任务</button>
          <div class="split-action">
            <button :disabled="busy" @click="emit('act', 'open')">
              <FolderOpen />打开原文
            </button>
            <button
              :disabled="busy"
              aria-label="更多文件操作"
              title="缓存原文、草稿和示例"
              @click="emit('files')"
            >
              <ChevronDown />
            </button>
          </div>
        </template>
      </template>
    </div>
    <Incremental
      v-if="!transient && !busyLink && status.valid && status.active"
      compact
      :scanning="scanning"
      :project="project"
      :status="status"
      :busy="busy"
      @act="(a, args) => emit('act', a, args)"
      @batch="emit('batch')"
      @packages="emit('packages')"
    />
    <div v-if="wiring" class="network-toolbar patch-tools">
      <b><Cable />连接模型</b>
      <small class="grow">拖线到翻译核心，或点击模型切换连接</small>
      <div class="bar">
        <button
          :aria-pressed="!split"
          :disabled="saving"
          @click="split = false"
        >
          <Route />按序回退
        </button>
        <button :aria-pressed="split" :disabled="saving" @click="split = true">
          <Split />并行分流
        </button>
      </div>
    </div>
    <div class="network-toolbar preview-tools" v-else-if="replaying">
      <span class="pill">离线回放</span><b>3 条本地模拟线路</b
      ><small>1,800 条文本 · 不联网，不计费</small> <span class="grow" /><button
        @click="play"
      >
        <Play />重新播放
      </button>
    </div>
    <div class="network-toolbar" v-else>
      <div class="network-filename">
        <button
          v-if="project"
          class="text"
          :title="project.file"
          @click="emit('files')"
        >
          <FileJson /><span class="trim">{{ project.file }}</span
          ><ChevronDown />
        </button>
        <span v-if="project?.sample" class="pill">示例</span>
        <button
          v-if="!project && status.project"
          class="secondary"
          :disabled="busy"
          @click="task"
        >
          <BookOpen />继续上次工作
        </button>
        <button v-else-if="!project" class="text" @click="emit('files')">
          <FileJson />选择原文或拖入 JSON<ChevronDown />
        </button>
      </div>
      <div
        class="mode-track"
        :style="{ '--mode': choice }"
        role="group"
        aria-label="翻译模式"
      >
        <button
          v-for="[value, label, info] of modes"
          :key="value"
          :disabled="busy"
          :aria-pressed="selected === value"
          :title="info"
          @click="pickMode(value)"
        >
          {{ label }}
        </button>
      </div>
      <button
        v-if="project && !urgent && canExport"
        :disabled="busy"
        class="primary run-job"
        @click="emit('act', 'export')"
      >
        <Download />导出译文
      </button>
      <button
        v-else-if="project"
        :disabled="busy"
        class="primary run-job"
        @click="task"
      >
        <LoaderCircle v-if="busyLink" class="spin" /><SquarePen
          v-else-if="!urgent"
        /><Zap v-else-if="local" /><Play v-else />
        {{
          busyLink
            ? "处理中"
            : !urgent
              ? "查看译稿"
              : local
                ? "离线处理"
                : "模型翻译"
        }}
      </button>
      <button
        v-else
        :disabled="busy"
        class="primary run-job"
        @click="emit('act', 'demo')"
      >
        <FlaskConical />试用技能示例
      </button>
    </div>
    <section
      class="network-field"
      :class="{
        compact,
        dragging: dragging,
        locked: plan.locked,
        snapping: plan.snap,
      }"
    >
      <div v-if="!wiring" class="board-tools">
        <template v-if="!transient && (canUndo || canRedo)">
          <button
            class="text"
            title="撤销画布操作 (Ctrl+Z)"
            aria-label="撤销画布操作"
            :disabled="!canUndo"
            @click="restore(false)"
          >
            <Undo2 />
          </button>
          <button
            class="text"
            title="重做画布操作 (Ctrl+Shift+Z)"
            aria-label="重做画布操作"
            :disabled="!canRedo"
            @click="restore(true)"
          >
            <Redo2 />
          </button>
        </template>
        <button
          class="text"
          title="自动排列"
          aria-label="自动排列"
          @click="arrange(plan.view)"
        >
          <LayoutGrid />
        </button>
        <button
          class="text"
          :aria-label="plan.locked ? '解锁布局' : '锁定布局'"
          :title="plan.locked ? '解锁布局' : '锁定布局'"
          :aria-pressed="plan.locked"
          @click="toggleLock"
        >
          <LockKeyhole v-if="plan.locked" /><LockKeyholeOpen v-else />
        </button>
      </div>
      <div
        class="mesh board"
        ref="field"
        :style="{ minHeight: height + 'px' }"
        :class="{
          dense: size.w < 850,
          compressed: !wiring && geometries.rules?.h < 53,
        }"
        @pointerover="point"
        @focusin="point"
        @pointerleave="highlight = ''"
        @focusout="highlight = ''"
      >
        <svg
          v-if="cable"
          class="cable-preview"
          :class="{ removing: cable.removing }"
          width="100%"
          height="100%"
          aria-hidden="true"
        >
          <path
            :d="cable.path"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
          />
        </svg>
        <Connections
          :boxes="geometries"
          :workers="workers"
          :tape="wiring ? [] : tape"
          :active="connected"
          :flows="flows"
          :show-text="plan.showText"
          :highlight="highlight"
          :run="busyLink"
          :revision="state.revision"
        />
        <button
          v-for="card of visible"
          :key="card.id"
          :data-node="card.node"
          :data-card="card.id"
          :data-account="card.account"
          :aria-pressed="wiring && card.account ? card.active : undefined"
          :disabled="wiring && saving"
          :class="[
            'node',
            card.group,
            {
              'route-node': card.group === 'worker' || card.group === 'local',
              inUse: card.active,
              missing: card.missing,
              routing: card.group === 'hub' && busyLink,
              moving: dragging === card.id,
              targeted: cable?.target === card.node,
              removing: cable?.target === card.node && cable.removing,
            },
          ]"
          :style="transform(card)"
          :title="
            wiring
              ? card.hint
              : replaying
                ? '查看模拟线路的并发与回传记录'
                : card.hint +
                  (plan.locked ? ' · 右键配置' : ' · 拖动移动，右键配置')
          "
          @pointerdown="wiring ? patch.down($event) : down($event, card)"
          @pointermove="wiring ? patch.move($event) : move($event)"
          @pointerup="wiring ? patch.finish($event) : finish($event)"
          @pointercancel="
            wiring ? patch.finish($event, true) : finish($event, true)
          "
          @lostpointercapture="
            wiring ? patch.finish($event, true) : finish($event, true)
          "
          @contextmenu.prevent="!transient && configure(card.id)"
          @keydown="!wiring && nudge(card, $event)"
          @click="wiring ? patch.click(card, $event) : click(card, $event)"
        >
          <span v-if="wiring" class="wire-port" aria-hidden="true"
            ><Check v-if="card.active" /><Plus v-else
          /></span>
          <span v-if="card.code" class="lang-tile">{{ card.code }}</span>
          <svg
            v-else-if="card.group === 'hub'"
            viewBox="0 0 36 32"
            fill="currentColor"
            aria-hidden="true"
          >
            <path d="M0 30 6 2h7l10 15 3-15h9l-6 28h-7L12 15 9 30Z" />
            <path d="M17 2h6l-1.7 8Z" opacity=".56" />
          </svg>
          <span
            v-else-if="card.group === 'worker' || card.group === 'local'"
            class="channel-icon"
          >
            <ProviderLogo v-if="card.brand" :kind="card.brand" /><component
              v-else
              :is="card.icon"
            />
          </span>
          <component
            v-else
            :is="card.icon"
            class="tile-icon"
            :class="{
              changed:
                card.node === 'check' && urgent && !replaying && !onlineRun,
              spin: card.node === 'check' && onlineRun,
            }"
          />
          <span class="node-label">
            <b class="trim">{{ custom(card.id).name || card.title }}</b>
            <small
              v-if="card.packet"
              class="trim packet-preview"
              :key="card.packet.seq"
              >{{ card.packet.text }}</small
            >
            <small v-else class="trim" :key="card.subtitle">{{
              card.subtitle
            }}</small>
          </span>
          <span
            v-if="card.badge"
            class="role-note"
            :class="{ transmitting: card.active && busyLink }"
            >{{ card.badge }}</span
          >
          <ArrowUpRight v-if="card.node === 'draft'" class="open-detail" />
          <span v-if="card.meter !== undefined" class="checkline"
            ><span :style="{ transform: 'scaleX(' + card.meter + ')' }"
          /></span>
        </button>
      </div>
    </section>
    <div v-if="wiring" class="feedline">
      <section class="patch-result feed-card">
        <div class="grow">
          <b>{{
            !order.length
              ? "至少连接一个模型"
              : order.length === 1
                ? "单路执行"
                : split
                  ? "并行分流"
                  : "按序回退"
          }}</b>
          <span class="trim" :title="chosen.map((p) => p.name).join('、')">{{
            chosen.map((p) => p.name).join(split ? " + " : " → ")
          }}</span>
          <small role="status">{{
            wireNote || "按接线顺序分配优先级，应用后生效。此处不会发送文本。"
          }}</small>
        </div>
        <span v-if="order.length" class="wire-limit"
          ><b>{{ capacity }}</b
          >并发上限</span
        >
      </section>
    </div>
    <ActivityLine
      v-else
      :preview="example"
      @preview="preview"
      :studio="studio"
      :status="status"
      :completed="completed"
      :can-cancel="canCancel"
      :cancelling="cancelling"
      :show-text="plan.showText"
      @edit="emit('edit')"
      @cancel="replaying ? exitPreview() : emit('cancel')"
      @file="emit('files')"
      @monitor="monitor = true"
    />
    <Monitor
      can-preview
      :replay="replaying"
      @preview="preview"
      :open="monitor"
      :job="job"
      :lineup="lineup"
      :parallel="parallel"
      :fallback="fallback"
      :cancelling="cancelling"
      @close="monitor = false"
      @cancel="replaying ? exitPreview() : emit('cancel')"
      @routes="
        monitor = false;
        emit('routes');
      "
    />
    <BoardOptions
      :busy="busy"
      :board="board"
      :cards="widgets"
      @routes="emit('routes', $event)"
    />
  </section>
</template>
