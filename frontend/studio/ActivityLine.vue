<script setup lang="ts">
import { computed, watch, ref, onBeforeUnmount } from "vue";
import {
  Activity,
  ArrowRight,
  FileJson,
  FlaskConical,
  Square,
} from "lucide-vue-next";
import ProviderLogo from "../ProviderLogo.vue";
import type { Studio, NetworkJob } from "./session";
import type { Status } from "../bridge";
const props = defineProps<{
  studio: Studio;
  preview?: NetworkJob;
  status: Status;
  completed: number;
  cancelling: boolean;
  showText: boolean;
  canCancel: boolean;
}>();
const emit = defineEmits<{
  edit: [];
  cancel: [];
  preview: [];
  monitor: [];
  file: [];
}>();
const { activity, project, rows, drafts } = props.studio;
const job = computed(() => props.preview ?? activity.value);
const t = computed(() => job.value?.traffic);
const latest = computed(() => t.value?.network?.tape.at(-1));
const responder = computed(() =>
  t.value?.network?.lanes.find((l) => l.id === latest.value?.id),
);
const via = computed(() => t.value?.last);
const kind = computed(
  () =>
    responder.value?.kind ||
    (via.value
      ? props.status.services?.accounts.find(
          (a) => a.id === via.value?.provider,
        )?.kind
      : job.value?.kind),
);
const time = ref(Date.now());
let clock = 0;
function clockState() {
  clearInterval(clock);
  time.value = Date.now();
  if (job.value?.running && !document.hidden)
    clock = window.setInterval(() => (time.value = Date.now()), 1000);
}
watch(() => job.value?.running, clockState, { immediate: true });
document.addEventListener("visibilitychange", clockState);
onBeforeUnmount(() => {
  clearInterval(clock);
  document.removeEventListener("visibilitychange", clockState);
});
const elapsed = computed(() => {
  const j = job.value;
  if (!j) return "";
  const ms = Math.max(0, (j.ended ?? time.value) - j.started);
  return j.running
    ? Math.floor(ms / 1000) + " 秒"
    : ms < 1000
      ? ms + " ms"
      : (ms / 1000).toFixed(1) + " 秒";
});
const pending = computed(() => rows.value.length - props.completed);
const label = computed(
  () =>
    responder.value?.name ||
    via.value?.to ||
    job.value?.account ||
    (job.value?.action === "rules"
      ? "离线处理"
      : project.value?.sample
        ? "离线示例"
        : project.value
          ? "本地草稿"
          : "等待读取原文"),
);
const summary = computed(() => {
  const j = job.value;
  if (j?.running && latest.value && !props.cancelling) {
    const r = latest.value;
    return (
      r.phase +
      " · " +
      r.count +
      " 条 · " +
      r.ms +
      " ms" +
      (props.showText ? "   " + r.text : "")
    );
  }
  if (j?.running || j?.failed || props.preview) return j?.stage ?? "";
  if (!project.value)
    return "选择或拖入一份 JSON，自动匹配三语原文和本地术语。";
  const counts = props.completed + " 条通过 · " + pending.value + " 条待处理";
  return (
    (j?.stage || "已载入") +
    " · " +
    counts +
    (drafts.size ? " · " + drafts.size + " 条未保存" : "")
  );
});
</script>
<template>
  <div class="feedline" :class="{ firing: job?.running, failed: job?.failed }">
    <div class="feed-card">
      <div class="feed-summary">
        <span class="signal-dot" :class="{ success: project && !pending }" />
        <div class="grow">
          <div class="feed-title">
            <ProviderLogo v-if="kind" :kind="kind" /><FlaskConical
              v-else-if="project?.sample"
            /><FileJson v-else />
            <b class="trim">{{ label }}</b>
            <span
              v-if="responder?.model || via?.model || job?.model"
              class="model-code trim"
              >{{ responder?.model || via?.model || job?.model }}</span
            >
            <span v-if="via" class="pill changing" :title="via.reason"
              >已回退 · {{ via.reason }}</span
            >
            <small v-if="job">{{ elapsed }}</small>
          </div>
          <p class="trim" role="status" :title="summary">{{ summary }}</p>
          <progress v-if="job?.running" :value="job.percent" max="100" />
        </div>
      </div>
      <button
        class="route-meters"
        v-if="t?.requests || t?.switches"
        title="查看回传明细"
        @click="emit('monitor')"
      >
        <span v-if="job?.running"
          ><b>{{ job.stats?.active ?? 0 }}</b
          >并发</span
        >
        <span
          ><b>{{ t.requests }}</b
          >请求</span
        >
        <span
          ><b>{{ t.reviews }}</b
          >审校</span
        >
        <span
          ><b>{{ t.switches }}</b
          >回退</span
        >
        <span v-if="t.tokens"
          ><b>{{ t.tokens.toLocaleString() }}</b
          >Token</span
        >
      </button>
      <div class="route-meters" v-else-if="project">
        <span
          ><b>{{ rows.length }}</b
          >原文</span
        >
        <span
          ><b>{{ studio.totals.value.memory }}</b
          >记忆</span
        >
        <span
          ><b>{{ studio.totals.value.rules }}</b
          >规则</span
        >
        <span
          ><b>{{ pending }}</b
          >待处理</span
        >
      </div>
      <button
        v-if="job?.running && canCancel"
        :disabled="cancelling"
        @click="emit('cancel')"
      >
        <Square />{{ preview ? "停止回放" : cancelling ? "正在取消…" : "取消" }}
      </button>
      <button v-else-if="preview" class="text" @click="emit('preview')">
        再次播放
      </button>
      <button v-else-if="project" class="text" @click="emit('edit')">
        校对译稿<ArrowRight />
      </button>
      <button
        v-else-if="!job?.running"
        class="secondary"
        @click="emit('preview')"
      >
        <Activity />并发回放
      </button>
    </div>
  </div>
</template>
