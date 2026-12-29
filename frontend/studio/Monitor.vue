<script setup lang="ts">
import { computed, shallowRef, ref, watch } from "vue";
import type { Delivery } from "../bridge";
import {
  X,
  Activity,
  ArrowRight,
  Route,
  Square,
  Inbox,
  Pause,
  Play,
} from "lucide-vue-next";
import Overlay from "../Overlay.vue";
import ProviderLogo from "../ProviderLogo.vue";
import type { RouteProfile } from "./playback";
import type { NetworkJob } from "./session";

const props = defineProps<{
  open: boolean;
  job?: NetworkJob;
  lineup: RouteProfile[];
  replay: boolean;
  canPreview?: boolean;
  parallel: boolean;
  fallback: boolean;
  cancelling: boolean;
}>();
defineEmits<{ close: []; routes: []; preview: []; cancel: [] }>();
const network = computed(() => props.job?.traffic?.network);
const lanes = computed(() => network.value?.lanes ?? []);
const frozen = shallowRef<Delivery[]>();
const filter = ref("");
const actionMode = computed(() => {
  if (network.value?.parallel ?? props.parallel) return "并行分流";
  return props.job?.traffic?.switches || props.fallback
    ? "按序回退"
    : "仅主模型";
});
const tape = computed(() => {
  const list = frozen.value ?? network.value?.tape ?? [];
  return list.filter((t) => !filter.value || filter.value === t.id).reverse();
});
function pause() {
  frozen.value = frozen.value ? undefined : (network.value?.tape ?? []).slice();
}
watch([() => props.open, () => props.job?.started], () => {
  filter.value = "";
  frozen.value = undefined;
});
const names = computed(
  () => new Map(lanes.value.map((lane) => [lane.id, lane])),
);
const active = computed(() =>
  props.job?.running ? lanes.value.reduce((n, l) => n + l.active, 0) : 0,
);
const rows = computed(() => lanes.value.reduce((n, l) => n + l.rows, 0));
// Read the header and per-account values from the same coordinator sample.
function sum(key: "requests" | "replies" | "tokens") {
  return lanes.value.length
    ? lanes.value.reduce((n, l) => n + l[key], 0)
    : props.job?.traffic?.[key] || 0;
}
</script>
<template>
  <Overlay :open="open" label="并发监视器" @close="$emit('close')">
    <section class="monitor">
      <div class="bar modal-head">
        <Activity />
        <h2 class="grow">并发监视器</h2>
        <button
          v-if="
            job?.running && ['batch', 'translate', 'rules'].includes(job.action)
          "
          :disabled="cancelling"
          @click="$emit('cancel')"
        >
          <Square />{{
            replay ? "退出回放" : cancelling ? "正在取消…" : "取消任务"
          }}
        </button>
        <button
          v-else-if="!job?.running && !replay"
          class="text"
          @click="$emit('routes')"
        >
          <Route />配置路由
        </button>
        <button aria-label="关闭监视器" class="text" @click="$emit('close')">
          <X />
        </button>
      </div>
      <p v-if="replay">本地回放 · 以下数据来自模拟线路，不会发送原文。</p>
      <div class="readout">
        <span
          >进行中<b>{{ active }}</b></span
        ><span
          >请求<b>{{ sum("requests") }}</b></span
        ><span
          >响应<b>{{ sum("replies") }}</b></span
        >
        <span
          >回传条次<b>{{ rows.toLocaleString() }}</b></span
        >
        <span
          >Token<b>{{
            sum("tokens") ? sum("tokens").toLocaleString() : "—"
          }}</b></span
        >
      </div>
      <h3>
        {{ job?.running ? "当前任务" : lanes.length ? "上次任务" : "待命线路"
        }}<small>{{ actionMode }}</small>
      </h3>
      <div v-if="lanes.length" class="workers-live">
        <button
          v-for="lane in lanes"
          :key="lane.id"
          class="bar detail-line"
          :aria-label="'只看 ' + lane.name + ' 的回传'"
          :aria-pressed="filter === lane.id"
          @click="filter = filter === lane.id ? '' : lane.id"
          :title="
            filter === lane.id ? '显示所有线路' : '只看这条线路的回传文本'
          "
        >
          <ProviderLogo :kind="lane.kind" />
          <div class="grow">
            <b class="trim">{{ lane.name }}</b
            ><small class="trim mono">{{ lane.model }}</small>
          </div>
          <div class="workload">
            <div class="bar">
              <b>{{
                lane.disabled
                  ? "已回退"
                  : job?.running && lane.waiting
                    ? "限流等待"
                    : job?.running
                      ? "并发 " + lane.active
                      : "峰值 " + lane.peak
              }}</b
              ><small> / {{ lane.limit }}</small>
            </div>
            <div class="load-track">
              <i
                :style="{
                  transform:
                    'scaleX(' +
                    Math.min(
                      1,
                      (job?.running ? lane.active : lane.peak) /
                        Math.max(1, lane.limit),
                    ) +
                    ')',
                }"
              />
            </div>
          </div>
          <div class="lane-data">
            {{ lane.replies }} 次响应<small
              >{{ lane.rows }} 条 · {{ lane.ms }} ms</small
            >
          </div>
          <div class="lane-data">
            {{ lane.tokens ? lane.tokens.toLocaleString() : "—" }} Token<small
              :class="{ danger: lane.errors }"
              >{{ lane.errors }} 次错误</small
            >
          </div>
        </button>
      </div>
      <template v-else>
        <div v-for="p in lineup" :key="p.id" class="bar detail-line">
          <ProviderLogo :kind="p.kind" /><b class="trim">{{ p.name }}</b
          ><small class="grow trim mono">{{ p.model }}</small
          ><small>并发上限 {{ p.concurrency }}</small>
        </div>
        <p v-if="!lineup.length">先连接模型，或使用离线处理。</p>
      </template>
      <div class="tape-bar bar">
        <h3>回传文本</h3>
        <button class="text selected-lane" v-if="filter" @click="filter = ''">
          <span class="trim">{{ names.get(filter)?.name }}</span
          ><X />
        </button>
        <span class="grow"></span>
        <small>最近 32 批</small>
        <button
          v-if="frozen || (job?.running && network?.tape.length)"
          class="text"
          @click="pause"
          :aria-pressed="!!frozen"
          title="仅暂停列表刷新，翻译任务继续运行"
        >
          <Play v-if="frozen" /><Pause v-else />{{
            frozen ? "恢复刷新" : "暂停刷新"
          }}
        </button>
      </div>
      <div v-if="!tape.length" class="blank">
        <Inbox />
        <p>
          {{
            filter
              ? "最近 32 批中暂无这条线路的回传。"
              : job?.running
                ? "正在等待模型返回…"
                : "模型返回的译文、耗时和批次将在这里显示。"
          }}
        </p>
      </div>
      <div v-else class="tape">
        <div class="entry" v-for="e in tape" :key="e.seq">
          <span class="mono">#{{ e.seq }}</span>
          <ProviderLogo :kind="names.get(e.id)?.kind || 'custom'" />
          <span class="trim">{{ names.get(e.id)?.name }}</span
          ><ArrowRight /><small>{{ e.phase }} · {{ e.count }} 条</small>
          <span class="wrap">{{ e.text }}</span
          ><small>{{ e.ms }} ms</small>
        </div>
      </div>
      <button
        class="text"
        v-if="canPreview && !replay && !job?.running"
        @click="$emit('preview')"
      >
        <Activity />播放离线并发演示
      </button>
      <p class="fine">
        按返回批次计数，专名、翻译和审校分别统计。每批只显示首条译文的前 56
        个字符。
      </p>
    </section>
  </Overlay>
</template>
<style scoped>
.monitor {
  width: 810px;
  padding: 0 22px 18px;
  overflow: auto;
}
.readout {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  margin: 20px 0;
  background: var(--side);
  padding: 14px 8px;
}
.readout span {
  padding-inline: 12px;
  border-right: 1px solid var(--line);
  font-size: 12px;
  color: var(--muted);
  overflow-wrap: anywhere;
}
.readout span:last-child {
  border: 0;
}
.readout b {
  display: block;
  font-size: 22px;
  margin-top: 4px;
  color: var(--fg);
  font-variant-numeric: tabular-nums;
}
h3 {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin: 20px 0 8px;
}
h3 small {
  font-weight: 430;
}
.detail-line {
  padding: 12px 0;
  border-top: 1px solid var(--line);
  gap: 16px;
  font-size: 13px;
}
.workers-live button.detail-line {
  width: 100%;
  border: 0;
  border-top: 1px solid var(--line);
  text-align: left;
  white-space: normal;
  border-radius: 0;
  justify-content: flex-start;
  background: transparent;
  font-weight: 400;
  padding-inline: 6px;
}
.workers-live button.detail-line:is(:hover, [aria-pressed="true"]) {
  background: var(--selected);
}
.workers-live button.detail-line[aria-pressed="true"] {
  box-shadow: inset 3px 0 var(--accent);
}
.detail-line .grow > * {
  display: block;
}
.tape-bar {
  margin: 16px 0 6px;
  gap: 8px;
}
.tape-bar h3 {
  margin: 0;
}
.tape-bar button {
  font-size: 12px;
  padding: 5px 8px;
  min-height: 28px;
}
.tape-bar .selected-lane {
  max-width: 38%;
  background: var(--selected);
  color: var(--accent);
}
.tape-bar button svg.lucide {
  width: 14px;
  height: 14px;
}
.tape-bar button[aria-pressed="true"] {
  color: var(--accent);
  background: var(--selected);
}
.detail-line .provider-logo {
  width: 25px;
  height: 25px;
}
.workload {
  width: 115px;
}
.workload .bar {
  gap: 4px;
}
.load-track {
  height: 5px;
  background: var(--line);
  margin-top: 7px;
}
.load-track i {
  background: var(--accent);
  height: 100%;
  display: block;
  transform-origin: left;
  transition: transform 0.21s var(--glide);
}
.lane-data {
  font-size: 12px;
  width: 125px;
  text-align: right;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.lane-data small {
  display: block;
  margin-top: 3px;
}
.tape {
  max-height: clamp(160px, 28vh, 290px);
  overflow: auto;
  overscroll-behavior: contain;
}
.detail-line .grow {
  min-width: 0;
}
.entry {
  display: grid;
  grid-template-columns: 39px 18px minmax(62px, 96px) 15px 76px 1fr 60px;
  gap: 10px;
  align-items: center;
  padding: 10px 0;
  border-top: 1px solid var(--quiet);
  font-size: 13px;
}
.entry .provider-logo,
.entry svg.lucide {
  width: 16px;
  height: 16px;
}
.entry .mono,
.entry svg.lucide {
  color: var(--dim);
}
.entry small:last-child {
  text-align: right;
}
.entry:first-child {
  animation: ink 0.2s var(--ease);
}
.fine {
  font-size: 12px;
  margin-top: 12px;
}
@media (max-width: 650px) {
  .monitor {
    padding-inline: 12px;
  }
  .readout {
    grid-template-columns: repeat(3, 1fr);
    gap: 8px 0;
  }
  .readout b {
    font-size: 17px;
  }
  .detail-line {
    gap: 7px;
  }
  .entry {
    grid-template-columns: 30px 18px minmax(50px, 1fr) auto 65px;
  }
  .entry span.wrap {
    grid-column: 1/-1;
    grid-row: 2;
  }
  .entry svg.lucide {
    display: none;
  }
  .entry small:last-child {
    grid-column: 5;
    grid-row: 1;
  }
  .workload {
    width: 82px;
  }
  .lane-data {
    flex: 1 0 40%;
    text-align: left;
  }
}
</style>
