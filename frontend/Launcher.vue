<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref, computed } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { Check, CircleAlert, LoaderCircle } from "lucide-vue-next";
import Brand from "./Brand.vue";
import WindowControls from "./WindowControls.vue";
import { dragTitle } from "./window";
import { task } from "./bridge";
import { depart } from "./motion";

const stage = ref("读取配置"),
  percent = ref(0),
  error = ref(""),
  seconds = ref(0);
const closing = ref(false),
  cancelling = ref(false);
const running = computed(() => percent.value === 100 && !error.value);
const title = computed(() =>
  error.value
    ? "启动报告"
    : running.value
      ? "游戏运行中"
      : cancelling.value
        ? "正在取消…"
        : "准备启动游戏",
);
const elapsed = computed(() =>
  [
    Math.floor(seconds.value / 3600),
    Math.floor(seconds.value / 60) % 60,
    seconds.value % 60,
  ]
    .map((n) => String(n).padStart(2, "0"))
    .join(":"),
);
let timer = 0,
  started = 0,
  disposed = false;
async function poll() {
  if (disposed || error.value) return;
  if (!running.value) {
    try {
      const p = await task();
      if (p) {
        cancelling.value = p.cancel;
        stage.value = p.stage;
        percent.value = p.percent;
        if (running.value) started = Date.now();
      }
    } catch {}
  } else seconds.value = Math.floor((Date.now() - started) / 1000);
  if (!disposed && !document.hidden && !error.value)
    timer = window.setTimeout(poll, running.value ? 1000 : 260);
}
function visibility() {
  clearTimeout(timer);
  if (!document.hidden) poll();
}
async function close() {
  if (closing.value) return;
  closing.value = true;
  if (!error.value && !running.value) cancelling.value = true;
  const animation =
    running.value || error.value
      ? await depart(document.getElementById("app"))
      : undefined;
  try {
    await invoke("launcher_close");
  } catch (e) {
    error.value = String(e);
  } finally {
    animation?.cancel();
    closing.value = false;
  }
}
onMounted(async () => {
  document.addEventListener("visibilitychange", visibility);
  timer = window.setTimeout(poll, 100);
  try {
    await invoke("launch_session");
  } catch (e) {
    error.value = String(e);
    clearTimeout(timer);
  }
});
onBeforeUnmount(() => {
  disposed = true;
  clearTimeout(timer);
  document.removeEventListener("visibilitychange", visibility);
});
</script>
<template>
  <section class="launchpanel">
    <div class="bar launch-head" @mousedown="dragTitle">
      <Brand /><small class="mono">LAUNCHER</small
      ><span class="grow" /><WindowControls
        compact
        @close="close"
        @error="error = $event"
      />
    </div>
    <div class="launch-report" role="status">
      <div class="bar">
        <h1 :key="title" class="ink-in">{{ title }}</h1>
        <span class="mono" v-if="running">{{ elapsed }}</span>
        <span class="mono" v-else-if="!error">{{ percent }}%</span>
      </div>
      <div class="summary">
        <CircleAlert v-if="error" class="danger" /><Check
          v-else-if="running"
          class="good"
        /><LoaderCircle v-else class="spin" />
        <span class="wrap" :key="stage" :class="{ 'ink-in': !running }">{{
          error || stage
        }}</span>
      </div>
      <progress
        v-if="!error"
        :value="percent"
        max="100"
        aria-label="启动进度"
      />
    </div>
    <div class="bar launch-controls">
      <small class="grow">{{
        error
          ? "日志仅保存在本机"
          : running
            ? "隐藏窗口后继续监控游戏进程"
            : "可在游戏启动前取消任务"
      }}</small>
      <button
        :disabled="closing || (cancelling && !error && !running)"
        @click="close"
      >
        {{ error ? "关闭" : running ? "隐藏窗口" : "取消启动" }}
      </button>
    </div>
  </section>
</template>
<style scoped>
.launchpanel {
  width: 100%;
  height: 100%;
  padding: 25px 30px 0;
  display: flex;
  flex-direction: column;
  background: var(--card);
  gap: 15px;
}
.launch-head {
  margin: -25px -30px 0;
  padding-left: 22px;
  height: 55px;
  border-bottom: 1px solid var(--line);
  flex-wrap: nowrap;
}
.launch-report {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: 17px;
}
.launch-report h1 {
  font-size: 27px;
}
.launch-report .mono {
  font-size: 22px;
  color: var(--accent);
  font-weight: 550;
}
.launchpanel small.mono {
  letter-spacing: 0.1em;
}
.summary {
  font-size: 14px;
  max-height: 85px;
  overflow: auto;
  display: flex;
  align-items: flex-start;
  gap: 9px;
  color: var(--muted);
}
.summary svg {
  margin-top: 3px;
}
.launch-controls {
  border-top: 1px solid var(--line);
  padding: 15px 0 19px;
  flex-wrap: nowrap;
}
.launchpanel progress {
  height: 6px;
  border-radius: 2px;
}
</style>
