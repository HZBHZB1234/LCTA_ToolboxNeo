<script setup lang="ts">
import { ref, computed, watch } from "vue";
import {
  Activity,
  Route,
  FileJson,
  BookOpen,
  FolderOpen,
  SquarePen,
  Languages,
  ArrowRight,
  Download,
  Square,
  Settings2,
  ChevronRight,
  Files,
  Zap,
  LoaderCircle,
} from "lucide-vue-next";
import type { Action, Status, Profile } from "../bridge";
import type { Studio, Filter, Scope } from "./session";
import Incremental from "./Incremental.vue";
import Monitor from "./Monitor.vue";
const props = defineProps<{
  studio: Studio;
  status: Status;
  scanning: boolean;
  busy: boolean;
  cancelling: boolean;
  completed: number;
  translationMode: string;
}>();
const emit = defineEmits<{
  act: [action: Action, args?: Record<string, unknown>];
  files: [];
  batch: [];
  edit: [scope?: Scope, filter?: Filter];
  routes: [];
  packages: [];
  game: [];
  mode: [mode: string];
  cancel: [];
  panel: [open: boolean];
}>();
const { project, rows, state, drafts, activity: job } = props.studio;
const monitor = ref(false);
watch(monitor, (open) => emit("panel", open));
const service = computed(() => props.status.services);
const lineup = computed(() => {
  const s = service.value;
  if (!s) return [];
  return Array.from(
    new Set([s.active, ...(s.fallback ? (s.backups ?? []) : [])]),
  )
    .map((id) => s.accounts.find((p) => p.id === id))
    .filter((p): p is Profile => !!p);
});
const parallel = computed(
  () => !!service.value?.parallel && lineup.value.length > 1,
);
const active = computed(() =>
  service.value?.accounts.find((a) => a.id === service.value?.active),
);
const outstanding = computed(() => rows.value.length - props.completed);
const mode = computed(() =>
  !active.value || state.offline
    ? "offline"
    : props.translationMode || "standard",
);
function chooseMode(e: Event) {
  const input = e.target as HTMLSelectElement;
  if (input.value !== "offline" && !active.value) {
    input.value = mode.value;
    emit("routes");
  } else emit("mode", input.value);
}
const exporting = computed(() => !outstanding.value && !project.value?.sample);
const working = computed(
  () =>
    job.value?.running &&
    ["translate", "batch", "rules"].includes(job.value.action),
);
</script>
<template>
  <section class="simple-desk">
    <header class="bar simple-head">
      <h1>翻译工作台</h1>
      <button class="text" :disabled="busy" @click="emit('routes')">
        <Route />配置路由
      </button>
      <button
        class="text"
        title="并发监视器"
        aria-label="并发监视器"
        @click="monitor = true"
      >
        <Activity /><span>并发监视器</span>
      </button>
      <button class="primary" :disabled="busy" @click="emit('act', 'open')">
        <FolderOpen />打开原文
      </button>
    </header>
    <div v-if="working" class="run-strip bar" role="status">
      <LoaderCircle class="spin" />
      <div class="grow">
        <strong class="trim">{{
          cancelling ? "正在取消…" : job?.stage
        }}</strong>
        <small v-if="job?.stats" class="run-metrics"
          >{{ job.stats.completed.toLocaleString() }} /
          {{ job.stats.total.toLocaleString() }} 条 ·
          {{ job.stats.speed.toFixed(1) }} 条/秒<template
            v-if="job.stats.eta != null"
          >
            · 约 {{ job.stats.eta }} 秒</template
          ></small
        >
        <progress aria-label="任务进度" :value="job?.percent ?? 0" max="100" />
      </div>
      <button
        v-if="job?.traffic?.requests"
        class="text"
        @click="monitor = true"
      >
        {{ job?.stats?.active || 0 }} 并发 · {{ job.traffic.replies }} 次响应
      </button>
      <button :disabled="cancelling" @click="emit('cancel')">
        <Square />取消
      </button>
    </div>
    <div class="simple-section" v-if="project && rows.length">
      <div class="bar">
        <h2 class="grow">当前译稿</h2>
        <span v-if="project.sample" class="pill">示例</span>
        <small v-if="drafts.size" class="changed"
          >{{ drafts.size }} 条未保存</small
        >
      </div>
      <div class="bar file-detail">
        <FileJson />
        <div class="grow">
          <b class="trim" :title="project.file">{{ project.file }}</b>
          <small
            >通过 {{ completed.toLocaleString() }} /
            {{ rows.length.toLocaleString() }} 条 ·
            {{ outstanding.toLocaleString() }} 条待处理</small
          >
        </div>
        <button @click="emit('edit')"><SquarePen />校对译稿</button>
        <button
          v-if="outstanding"
          class="primary"
          :disabled="busy"
          @click="emit('act', mode === 'offline' ? 'rules' : 'translate')"
        >
          <Zap v-if="mode === 'offline'" /><Languages v-else />{{
            mode === "offline" ? "离线处理" : "模型翻译"
          }}
        </button>
        <button
          v-else-if="exporting"
          class="primary"
          :disabled="busy"
          @click="emit('act', 'export')"
        >
          <Download />导出译文
        </button>
      </div>
    </div>
    <div class="bar section-head">
      <h2 class="grow">增量补译</h2>
      <small v-if="status.valid">韩文原文 · 日英对照</small>
    </div>
    <Incremental
      :scanning="scanning"
      @game="emit('game')"
      :status="status"
      :project="project"
      :busy="busy"
      @packages="emit('packages')"
      @batch="emit('batch')"
      @act="(a, args) => emit('act', a, args)"
    />
    <div class="simple-files bar">
      <button
        v-if="!project && status.project"
        class="secondary"
        :disabled="busy"
        @click="emit('act', 'project')"
      >
        <BookOpen />继续上次工作<ArrowRight />
      </button>
      <button class="text" :disabled="busy" @click="emit('files')">
        <Settings2 />高级设置 · 自定义翻译源<ChevronRight />
      </button>
      <button class="text" :disabled="busy" @click="emit('batch')">
        <Files />批量任务
      </button>
    </div>
    <div class="simple-translation">
      <div class="bar section-head">
        <h2 class="grow">翻译服务</h2>
        <small v-if="active">{{
          parallel
            ? lineup.length + " 路并行"
            : lineup.length > 1
              ? "按序回退"
              : "仅主模型"
        }}</small>
        <select
          aria-label="当前翻译模式"
          :value="mode"
          :disabled="busy"
          @change="chooseMode"
        >
          <option value="offline">离线处理</option>
          <option value="quick">快速翻译</option>
          <option value="standard">标准翻译</option>
          <option value="quality">精校翻译</option>
        </select>
      </div>
    </div>
    <Monitor
      :open="monitor"
      :job="job"
      :lineup="lineup"
      :parallel="parallel"
      :fallback="lineup.length > 1"
      :replay="false"
      :can-preview="false"
      :cancelling="cancelling"
      @cancel="emit('cancel')"
      @close="monitor = false"
      @routes="
        monitor = false;
        emit('routes');
      "
    />
  </section>
</template>
<style scoped>
.simple-head {
  padding: 23px 0 20px;
  border-bottom: 1px solid var(--line);
}
.simple-desk .section-head {
  padding: 18px 0 8px;
}
.simple-desk h2 {
  margin: 0;
}
.simple-head h1 {
  white-space: nowrap;
}
.simple-files {
  padding: 12px 0;
  flex-wrap: wrap;
  gap: 10px;
}
.simple-files .text {
  padding-inline: 4px;
}
.simple-files .text:last-child {
  margin-left: auto;
}
.simple-translation select {
  width: auto;
  padding: 4px 10px;
  min-height: 32px;
  font-size: 13px;
}
.simple-translation .section-head {
  border-bottom: 1px solid var(--line);
  padding-top: 11px;
}
.simple-section {
  padding: 17px 0;
  border-bottom: 1px solid var(--line);
}
.file-detail {
  padding: 10px 0 0;
  flex-wrap: wrap;
  gap: 12px;
}
.file-detail .grow {
  flex-basis: 210px;
}
.file-detail b,
.file-detail small,
.run-strip strong {
  display: block;
}
.file-detail small {
  margin-top: 4px;
}
.file-detail > svg.lucide {
  width: 24px;
  height: 24px;
  color: var(--accent);
}
.run-strip {
  background: var(--selected);
  margin: 14px 0 3px;
  padding: 12px 14px;
  animation: ink 0.18s var(--ease);
}
.run-metrics {
  display: block;
  font-variant-numeric: tabular-nums;
  margin-top: 3px;
}
.run-strip progress {
  margin-top: 7px;
}
.run-strip > svg {
  color: var(--accent);
}
@media (max-height: 700px) {
  .simple-head {
    padding: 12px 0;
  }
  .simple-section {
    padding: 10px 0;
  }
  .simple-desk .section-head {
    padding-top: 10px;
  }
  .simple-files {
    padding: 7px 0;
  }
}
@media (max-width: 940px) {
  .simple-head h1 {
    font-size: 22px;
  }
  .simple-head {
    gap: 5px;
  }
  .simple-head button {
    font-size: 12px;
    padding-inline: 9px;
  }
}
@media (max-width: 767px) {
  .simple-head h1 {
    flex-basis: 100%;
  }
  .simple-head {
    flex-wrap: wrap;
  }
  .simple-head button.text span {
    display: none;
  }
  .simple-files .text:last-child {
    margin-left: 0;
  }
}
@media (max-width: 560px) {
  .file-detail .grow,
  .run-strip .grow {
    flex: 1 0 calc(100% - 40px);
  }
  .run-strip {
    flex-wrap: wrap;
  }
  .file-detail button {
    flex: 1;
  }
}
</style>
