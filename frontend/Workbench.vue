<script setup lang="ts">
import {
  ref,
  defineAsyncComponent,
  computed,
  watch,
  onMounted,
  onBeforeUnmount,
  nextTick,
} from "vue";
import {
  ArrowUpRight,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronsRight,
  Circle,
  CircleAlert,
  Download,
  FileJson,
  Files,
  FolderOpen,
  Keyboard,
  Languages,
  LoaderCircle,
  Maximize2,
  Minimize2,
  PencilLine,
  Search,
  Settings2,
  X,
  Zap,
  BarChart3,
  Workflow,
  Save,
  PanelLeftClose,
  PanelLeftOpen,
  ListFilter,
} from "lucide-vue-next";
import type { Action, Status, RouteChange } from "./bridge";
import Overlay from "./Overlay.vue";
import Providers from "./Providers.vue";
import SimpleDesk from "./studio/SimpleDesk.vue";
const Network = defineAsyncComponent(() => import("./studio/Network.vue"));
import RouteDialog from "./studio/RouteDialog.vue";
import Welcome from "./studio/Welcome.vue";
import VirtualList from "./studio/VirtualList.vue";
import BatchPanel from "./studio/BatchPanel.vue";
import SourceText from "./studio/SourceText.vue";
import Translation from "./studio/Translation.vue";
import {
  type Studio,
  type Scope,
  scopes,
  type Filter,
  needs,
  original,
} from "./studio/session";
import { location, useQueue } from "./studio/queue";

const props = defineProps<{
  studio: Studio;
  canvas: boolean;
  scanning: boolean;
  translationMode: string;
  status: Status;
  cancelling: boolean;
  refresh: () => Promise<void>;
  busy: boolean;
  review: (i?: number) => Promise<boolean>;
}>();
const emit = defineEmits<{
  act: [action: Action, args?: Record<string, unknown>];
  settings: [];
  packages: [];
  game: [];
  notify: [msg: string, bad?: boolean];
  panel: [open: boolean];
  lock: [value: boolean];
  mode: [value: string];
  cancel: [];
}>();
const { project, rows, state, drafts } = props.studio;
const {
  active: row,
  length,
  position,
  indexAt,
  searching,
  move,
  select,
  clear,
  nextPending,
} = useQueue(props.studio);
const queue = ref<InstanceType<typeof VirtualList>>();
const editor = ref<InstanceType<typeof Translation>>();
const search = ref<HTMLInputElement>(),
  scroll = ref<HTMLElement>();
const panel = ref<"" | "batch" | "files" | "keys" | "usage" | "routes">("");
const service = ref<InstanceType<typeof Providers>>(),
  providerOpen = ref(false);
const routeTarget = ref(""),
  networkPanel = ref(false),
  wiring = ref(false);
function routes(id = "") {
  routeTarget.value = id;
  panel.value = "routes";
}
const editing = computed(() => !!project.value && state.view === "editor");
async function commit(change: RouteChange) {
  return !!(await service.value?.routes(change));
}
function createAccount(custom = false) {
  panel.value = "";
  nextTick(() => (custom ? service.value?.custom() : service.value?.library()));
}
function edit(scope?: Scope, kind?: Filter) {
  if (!project.value) return;
  if (scope || kind) {
    state.query = "";
    state.scope = scope ?? "";
    state.filter = kind ?? "all";
    collapse.value = false;
  }
  state.view = "editor";
  nextTick(() => queue.value?.reveal(position.value));
}
function network() {
  state.view = "network";
  state.focus = false;
}
const scanFirst = ref(false),
  saving = ref(false),
  collapse = ref(false);
const filters: [Filter, string][] = [
  ["all", "全部"],
  ["pending", "待处理"],
  ["issue", "待复核"],
  ["dirty", "未保存"],
];
const shortcuts = [
  ["定位条目", "Ctrl F"],
  ["上一条 / 下一条", "Alt ↑ / ↓"],
  ["下一条待处理", "Alt Enter"],
  ["保存并检查", "Ctrl S"],
  ["保存全部修改", "Ctrl Shift S"],
  ["保存并前往下一条", "Ctrl Enter"],
  ["切换专注模式", "Ctrl Shift F"],
  ["退出专注模式", "Esc"],
];
const completed = computed(() => {
  let value = rows.value.length - state.pending;
  for (const i of drafts.keys()) if (!needs(rows.value[i])) value--;
  return value;
});
const percent = computed(() =>
  Math.floor((completed.value / Math.max(1, rows.value.length)) * 100),
);
const notice = computed(() => project.value?.file.startsWith("noticeDetail_"));
const hideRail = computed(() => state.focus || collapse.value);
const exportMessage = computed(() =>
  project.value?.sample
    ? "示例仅供预览，打开真实原文后可导出。"
    : drafts.size
      ? "请先保存全部修改。"
      : state.pending
        ? "请先处理剩余 " + state.pending + " 条。"
        : notice.value
          ? "公告会导出至 translations/notices"
          : "导出到 translations/output",
);
const number = (index: number) => String(index + 1).padStart(3, "0");
const send = (action: Action, args?: Record<string, unknown>) => {
  panel.value = "";
  emit("act", action, args);
};
function batch(scan = false) {
  scanFirst.value = scan;
  panel.value = "batch";
}
function mode() {
  state.view = "editor";
  state.focus = !state.focus;
  if (state.focus) nextTick(() => editor.value?.focus());
}
function filter(v: Filter) {
  state.filter = v;
  nextTick(() => queue.value?.reveal(position.value));
}
function focusSearch() {
  state.view = "editor";
  collapse.value = false;
  state.focus = false;
  nextTick(() => {
    search.value?.focus();
    search.value?.select();
  });
}
async function save(advance = false, all = false) {
  if (saving.value || props.busy) return;
  const selected = state.index;
  if (
    all
      ? !drafts.size
      : !row.value || !(drafts.get(selected) ?? row.value.cn)?.trim()
  )
    return;
  saving.value = true;
  const ok = await props.review(all ? undefined : selected);
  saving.value = false;
  if (!ok || !advance || !rows.value[selected] || needs(rows.value[selected]))
    return;
  // A successful save can already remove the item from a filtered queue.
  if (state.index === selected && position.value >= 0) move(1);
  await nextTick();
  editor.value?.focus();
}
function hot(e: KeyboardEvent) {
  if (
    e.defaultPrevented ||
    wiring.value ||
    !project.value ||
    e.isComposing ||
    panel.value ||
    document.querySelector("dialog[open]")
  )
    return;
  const key = e.key.toLowerCase();
  if (e.ctrlKey && key === "f") {
    e.preventDefault();
    if (e.shiftKey) mode();
    else focusSearch();
  } else if (!editing.value) {
    return;
  } else if (e.ctrlKey && (key === "s" || key === "enter")) {
    e.preventDefault();
    save(key === "enter", key === "s" && e.shiftKey);
  } else if (
    e.altKey &&
    (key === "arrowdown" || key === "arrowup" || key === "enter")
  ) {
    e.preventDefault();
    if (key === "enter") nextPending();
    else move(key === "arrowdown" ? 1 : -1);
  } else if (key === "escape") {
    if (state.focus) state.focus = false;
    else if (document.activeElement === search.value) clear();
  }
}
function keyList(e: KeyboardEvent) {
  if (e.altKey || e.isComposing) return;
  const keys: Record<string, () => void> = {
    ArrowUp: () => move(-1),
    ArrowDown: () => move(1),
    Home: () => select(0),
    End: () => select(length.value - 1),
    Enter: () => editor.value?.focus(),
  };
  if (keys[e.key]) {
    e.preventDefault();
    keys[e.key]();
  }
}
watch([panel, providerOpen, networkPanel], () =>
  emit("panel", !!panel.value || providerOpen.value || networkPanel.value),
);
watch(editing, () => {
  networkPanel.value = false;
  wiring.value = false;
});
watch(
  () => state.index,
  () =>
    nextTick(() => {
      if (scroll.value) scroll.value.scrollTop = 0;
      queue.value?.reveal(position.value);
    }),
);
onMounted(() => window.addEventListener("keydown", hot));
onBeforeUnmount(() => {
  window.removeEventListener("keydown", hot);
  emit("panel", false);
});
</script>
<template>
  <div
    class="studio"
    :class="{
      loaded: editing,
      network: !editing && canvas,
      simple: !editing && !canvas,
      concentrate: state.focus,
      collapsed: hideRail,
    }"
  >
    <SimpleDesk
      v-if="!editing && !canvas"
      :scanning="scanning"
      @game="emit('game')"
      :studio="studio"
      :status="status"
      :busy="busy"
      :cancelling="cancelling"
      :completed="completed"
      :translation-mode="translationMode"
      @act="send"
      @files="panel = 'files'"
      @batch="batch()"
      @edit="edit"
      @routes="routes"
      @packages="emit('packages')"
      @mode="emit('mode', $event)"
      @cancel="emit('cancel')"
      @panel="networkPanel = $event"
    />
    <Network
      v-if="!editing && canvas"
      :scanning="scanning"
      :translation-mode="translationMode"
      @packages="emit('packages')"
      :commit="commit"
      @wiring="wiring = $event"
      :status="status"
      :busy="busy"
      :studio="studio"
      :completed="completed"
      :cancelling="cancelling"
      :export-message="exportMessage"
      @edit="edit"
      @act="send"
      @batch="batch()"
      @files="panel = 'files'"
      @panel="networkPanel = $event"
      @routes="routes"
      @settings="emit('settings')"
      @picker="service?.picker()"
      @create="createAccount()"
      @mode="emit('mode', $event)"
      @cancel="emit('cancel')"
      @usage="panel = 'usage'"
    />
    <div v-if="project && editing" class="editor-suite">
      <header class="filebar">
        <button
          class="text back-network"
          :aria-label="canvas ? '返回翻译网络' : '返回翻译工作台'"
          :title="canvas ? '返回翻译网络' : '返回翻译工作台'"
          @click="network"
        >
          <Workflow /><span>{{
            canvas ? "翻译网络" : "翻译工作台"
          }}</span></button
        ><span class="divider" />
        <button
          class="text file-menu"
          :title="project.file + ' · 打开其他原文'"
          @click="panel = 'files'"
        >
          <FileJson /><span class="trim">{{ project.file }}</span
          ><ChevronDown />
        </button>
        <small v-if="project.sample" class="pill">示例</small>
        <div class="grow" />
        <button
          v-if="drafts.size"
          class="secondary save-all"
          :disabled="busy"
          @click="save(false, true)"
          title="保存全部修改 (Ctrl+Shift+S)"
        >
          <Save /><span>保存全部</span>{{ drafts.size }}
        </button>
        <button
          class="batch-btn"
          title="批量任务"
          aria-label="批量任务"
          @click="batch()"
        >
          <Files /><span>批量任务</span>
        </button>
        <button
          title="打开原文"
          aria-label="打开原文"
          :disabled="busy"
          class="open-file"
          @click="send('open')"
        >
          <FolderOpen /><span>打开原文</span>
        </button>
        <button
          class="export-button primary"
          :disabled="busy || !!state.pending || !!drafts.size || project.sample"
          :title="exportMessage"
          @click="send('export')"
        >
          <Download />导出
        </button>
        <button
          class="text"
          :title="
            state.focus ? '退出专注模式 (Esc)' : '专注模式 (Ctrl+Shift+F)'
          "
          :aria-label="state.focus ? '退出专注模式' : '专注模式'"
          @click="mode"
        >
          <Minimize2 v-if="state.focus" /><Maximize2 v-else />
        </button>
      </header>
      <section class="progress-row">
        <div class="bar progress-info">
          <b>校验进度</b
          ><span class="mono">{{ completed }} / {{ rows.length }}</span>
          <div
            class="meter"
            role="progressbar"
            aria-label="校验进度"
            :aria-valuenow="completed"
            :aria-valuemax="rows.length"
            aria-valuemin="0"
          >
            <span
              :style="{
                transform:
                  'scaleX(' + completed / Math.max(1, rows.length) + ')',
              }"
            />
          </div>
          <b class="mono">{{ percent }}%</b>
          <button
            class="text next-pending"
            :disabled="completed === rows.length"
            title="定位下一条待处理 (Alt+Enter)"
            @click="nextPending"
          >
            {{ rows.length - completed }} 条待处理 <ChevronsRight />
          </button>
        </div>
        <span class="grow" />
        <div class="bar processing">
          <button class="text" :disabled="busy" @click="send('rules')">
            <Zap />离线处理
          </button>
          <button class="secondary" :disabled="busy" @click="send('translate')">
            <Languages />模型翻译
          </button>
        </div>
      </section>
      <div class="desk">
        <section class="rail" v-if="!hideRail">
          <div class="queue-title bar">
            <b>文本条目</b><small class="mono">{{ length }}</small
            ><span class="grow" />
            <button
              class="text"
              title="收起条目列表"
              aria-label="收起条目列表"
              @click="collapse = true"
            >
              <PanelLeftClose />
            </button>
          </div>
          <div class="field-with-icon">
            <LoaderCircle v-if="searching" class="spin" /><Search v-else />
            <input
              ref="search"
              v-model="state.query"
              spellcheck="false"
              placeholder="搜索文本或 ID"
              aria-label="搜索文本或 ID"
              @keydown.enter.prevent="!$event.isComposing && editor?.focus()"
            />
            <button
              class="text"
              v-if="state.query"
              aria-label="清除搜索"
              @click="state.query = ''"
            >
              <X />
            </button>
            <kbd v-else>Ctrl F</kbd>
          </div>
          <div class="tabs rail-tabs">
            <button
              v-for="[value, name] of filters"
              :key="value"
              :aria-pressed="state.filter === value"
              @click="filter(value)"
            >
              {{ name }}
            </button>
          </div>
          <button
            class="text scope"
            v-if="state.scope"
            @click="state.scope = ''"
          >
            {{ scopes[state.scope] }}<X />
          </button>
          <VirtualList
            v-if="length"
            ref="queue"
            class="queue"
            :count="length"
            :height="62"
            :current="position"
            v-slot="{ position: pos }"
            aria-label="原文条目"
            tabindex="0"
            role="listbox"
            :aria-activedescendant="'row-' + state.index"
            @keydown="keyList"
          >
            <button
              class="row-item"
              :key="indexAt(pos)"
              :id="'row-' + indexAt(pos)"
              role="option"
              tabindex="-1"
              :aria-setsize="length"
              :aria-posinset="pos + 1"
              :aria-selected="position === pos"
              @click="
                select(pos);
                queue?.focus();
              "
            >
              <span class="row-meta">
                <span class="mono">{{ number(indexAt(pos)) }}</span>
                <span class="trim">{{
                  rows[indexAt(pos)].speaker ||
                  location(rows[indexAt(pos)].label)
                }}</span>
                <PencilLine
                  v-if="drafts.has(indexAt(pos))"
                  class="changed"
                  aria-label="未保存"
                />
                <CircleAlert
                  v-else-if="rows[indexAt(pos)].issues.length"
                  class="changed"
                  aria-label="待复核"
                />
                <Circle
                  v-else-if="needs(rows[indexAt(pos)])"
                  aria-label="未翻译"
                />
                <Check v-else class="good" aria-label="已通过" />
              </span>
              <span class="row-content trim">{{
                (drafts.get(indexAt(pos)) ?? rows[indexAt(pos)].cn) ||
                original(rows[indexAt(pos)])
              }}</span>
            </button>
          </VirtualList>
          <div v-else class="blank">
            <Search />
            <p>{{ searching ? "正在搜索…" : "没有匹配的文本" }}</p>
            <button class="text" @click="clear">清除筛选</button>
          </div>
        </section>
        <section class="detail">
          <div class="detail-head bar">
            <button
              class="text"
              v-if="collapse && !state.focus"
              aria-label="展开条目列表"
              title="展开条目列表"
              @click="collapse = false"
            >
              <PanelLeftOpen />
            </button>
            <template v-if="row">
              <b class="pill">{{ row.kind }}</b>
              <span class="mono trim" :title="row.label">{{
                location(row.label)
              }}</span>
              <span v-if="row.speaker" class="speaker trim">{{
                row.speaker
              }}</span>
            </template>
            <span class="grow" />
            <div class="pager">
              <button
                class="text"
                title="上一条 (Alt+↑)"
                aria-label="上一条"
                :disabled="position <= 0"
                @click="move(-1)"
              >
                <ChevronLeft />
              </button>
              <span class="mono"
                >{{ Math.max(0, position + 1) }} / {{ length }}</span
              >
              <button
                class="text"
                title="下一条 (Alt+↓)"
                aria-label="下一条"
                :disabled="position >= length - 1"
                @click="move(1)"
              >
                <ChevronRight />
              </button>
            </div>
          </div>
          <div v-if="row" class="document" ref="scroll">
            <SourceText
              :key="state.index"
              class="ink-in"
              :row="row"
              :glossary="project.glossary"
              :language="status.config.lang"
              :busy="busy"
              @insert="editor?.insert($event)"
              @notify="(msg, bad) => emit('notify', msg, bad)"
            />
            <Translation
              ref="editor"
              :row="row"
              :studio="studio"
              :glossary="project.glossary"
              :busy="busy"
              :saving="saving"
              @save="save"
              @translate="send('translate', { index: state.index })"
              @notify="(msg, bad) => emit('notify', msg, bad)"
            />
          </div>
          <div class="blank" v-else>
            <ListFilter />
            <h3>当前筛选下没有条目</h3>
            <button @click="clear">查看全部</button>
          </div>
        </section>
      </div>
    </div>
    <div class="engine-row" :inert="wiring" :class="{ muted: wiring }">
      <Providers
        ref="service"
        compact
        :status="status"
        :busy="busy"
        :refresh="refresh"
        @lock="emit('lock', $event)"
        @modal="providerOpen = $event"
        @notify="(msg, bad) => emit('notify', msg, bad)"
        @settings="emit('settings')"
      />
      <button
        class="text model-settings"
        @click="emit('settings')"
        title="模型设置"
        aria-label="模型设置"
      >
        <Settings2 /><span>模型设置</span>
      </button>
      <button v-if="status.usage?.calls" class="text" @click="panel = 'usage'">
        <BarChart3 />用量
      </button>
      <span class="grow" />
      <small v-if="project" class="export-tip trim" :title="exportMessage">{{
        project.sample ? "示例仅供预览" : project.terms + " 个术语"
      }}</small>
      <small v-else-if="canvas" class="engine-summary"
        >并发 {{ status.config.concurrency }} · 自动复用已校验的译文</small
      >
      <button
        v-if="project"
        class="text"
        title="快捷键"
        aria-label="快捷键"
        @click="panel = 'keys'"
      >
        <Keyboard />
      </button>
      <button
        class="text output"
        title="输出目录"
        aria-label="输出目录"
        @click="send('folder', { id: notice ? 'notices' : 'output' })"
      >
        <span>输出目录</span><ArrowUpRight />
      </button>
    </div>
  </div>
  <RouteDialog
    :target="routeTarget"
    :open="panel === 'routes'"
    :busy="busy"
    :status="status"
    :commit="commit"
    @close="panel = ''"
    @create="createAccount"
  />
  <BatchPanel
    :status="status"
    :open="panel === 'batch'"
    :scan-first="scanFirst"
    :busy="busy"
    @act="(a, args) => emit('act', a, args)"
    @close="panel = ''"
  />
  <Overlay
    :open="panel === 'files' || panel === 'keys' || panel === 'usage'"
    :label="
      panel === 'files' ? '打开原文' : panel === 'keys' ? '快捷键' : '模型用量'
    "
    @close="panel = ''"
  >
    <section
      class="modal studio-dialog"
      :class="{ library: panel === 'files' }"
    >
      <div class="bar">
        <h2 class="grow">
          {{
            panel === "files"
              ? "打开原文"
              : panel === "keys"
                ? "快捷键"
                : "模型用量"
          }}
        </h2>
        <button class="text" aria-label="关闭" @click="panel = ''">
          <X />
        </button>
      </div>
      <Welcome
        v-if="panel === 'files'"
        :status="status"
        :busy="busy"
        :current="!!project"
        @act="send"
        @scan="batch(true)"
        @batch="batch()"
      />
      <div v-if="panel === 'keys'" class="rows">
        <div v-for="[description, keys] in shortcuts" class="line">
          <span class="grow">{{ description }}</span
          ><kbd>{{ keys }}</kbd>
        </div>
      </div>
      <template v-if="panel === 'usage' && status.usage">
        <p>{{ status.config.model }} · {{ status.usage.calls }} 次模型响应</p>
        <div class="rows">
          <div class="line">
            <span class="grow">输入 / 输出</span
            >{{ status.usage.input ?? "未上报" }} /
            {{ status.usage.output ?? "未上报" }} Token
          </div>
          <div class="line">
            <span class="grow">缓存 / 推理</span
            >{{ status.usage.cached ?? "—" }} /
            {{ status.usage.reasoning ?? "—" }} Token
          </div>
          <div class="line">
            {{
              status.usage.cost == null
                ? status.usage.allowance != null
                  ? "订阅额度用量 " + status.usage.allowance.toFixed(6)
                  : "暂无费用估算"
                : "已计价部分约 " +
                  status.usage.cost.toFixed(5) +
                  " " +
                  status.usage.currency
            }}
          </div>
        </div>
        <p>
          共 {{ status.usage.reported }} 次有用量，{{ status.usage.priced }}
          次可计价。按请求时的单价累计，仅包含模型返回的数据。
        </p>
      </template>
    </section>
  </Overlay>
</template>
