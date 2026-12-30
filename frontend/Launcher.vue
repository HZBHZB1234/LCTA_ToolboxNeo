<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { CircleAlert, Check, Play, LoaderCircle } from "lucide-vue-next";
import { task } from "./bridge";
import { appWindow } from "./window";
import TitleBar from "./TitleBar.vue";
const stage = ref("读取配置"),
  percent = ref(0),
  error = ref(""),
  seconds = ref(0);
let timer = 0,
  started = 0;
onMounted(async () => {
  timer = window.setInterval(async () => {
    try {
      const p = await task();
      if (!p) return;
      stage.value = p.cancel ? "正在取消…" : p.stage;
      percent.value = p.stage.startsWith("游戏运行中") ? 100 : Math.min(99,p.percent);
      if (p.percent === 100) {
        if (!started) started = Date.now();
        seconds.value = Math.floor((Date.now() - started) / 1000);
      }
    } catch {}
  }, 200);
  try {
    await invoke("launch_session");
  } catch (e) {
    error.value = String(e);
    clearInterval(timer);
  }
});
onBeforeUnmount(() => clearInterval(timer));
</script>
<template>
  <section class="launchpanel">
    <TitleBar compact>
      <small>LCTA NEO　 /　 LAUNCHER</small>
    </TitleBar>
    <div class="bar headline">
      <h1>
        {{ error ? "启动报告" : percent === 100 ? "游戏运行中" : "准备启动游戏" }}
      </h1>
      <Check v-if="percent === 100 && !error" /><CircleAlert
        v-else-if="error"
      /><LoaderCircle class="spin" v-else />
    </div>
    <div class="summary">{{ error || stage }}</div>
    <progress v-if="!error" :value="percent" max="100" />
    <div class="bar end">
      <small class="grow">{{
        error
          ? "日志仅保存在本机"
          : percent === 100
            ? "已运行 " + seconds + " 秒 · 隐藏后继续监控"
            : "可在游戏启动前取消任务"
      }}</small>
      <button class="primary" @click="appWindow?.close()">
        {{ error ? "关闭" : percent === 100 ? "隐藏窗口" : "取消启动" }}
      </button>
    </div>
  </section>
</template>
<style scoped>
.launchpanel {
  width: 100%;
  padding: 0 32px 32px;
  display: flex;
  flex-direction: column;
  gap: 16px;
  background: linear-gradient(140deg, #202023, #0c0c0d);
}
.launchpanel .titlebar {
  margin-inline: -32px;
  padding-left: 32px;
}
.launchpanel .headline {
  margin-top: 14px;
}
.launchpanel h1 {
  font-size: 30px;
}
.launchpanel .summary {
  font-size: 14px;
  line-height: 1.6;
  max-height: 90px;
  overflow: auto;
  overflow-wrap: anywhere;
  color: #ddd;
}
.launchpanel .end {
  margin-top: auto;
}
.launchpanel progress {
  height: 8px;
}
</style>
