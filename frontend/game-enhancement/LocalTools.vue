<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import type { Controller } from "./useGameEnhancement";
import { version } from "../../package.json";
import catalog from "../../crates/game-enhancement/data/catalog.json" with { type: "json" };
import rules from "../../crates/game-enhancement/data/mods.json" with { type: "json" };
const props = defineProps<{ control: Controller }>();
const c = props.control;
const sessionCheck = computed(() => {
  const id = c.session?.sessionId;
  const real = c.view?.real;
  if (!id) return "无会话";
  if (real && real.sessionId !== id) return "会话不一致，请刷新";
  if (c.session?.phase === "inert" || c.session?.phase === "fault")
    return "会话已结束";
  return `会话 ${id.slice(0, 8)} · 核对一致`;
});
const tableState = computed(
  () =>
    `v${version} · 协议 1 · 目录 ${catalog.length} 条 · 修改项 ${rules.fields.length} / 动作 ${rules.actions.length}`,
);
const theme = ref(false),
  estimate = ref(false),
  progress = ref(0),
  limit = ref(1000),
  gain = ref(0);
const result = computed(() => {
  if (
    ![progress.value, limit.value, gain.value].every(
      (n) => Number.isSafeInteger(n) && n >= 0 && n <= 10000000,
    ) ||
    limit.value < 1 ||
    progress.value > limit.value
  )
    return "请核对进度与上限";
  const left = limit.value - progress.value;
  return left === 0
    ? "已达上限"
    : gain.value > 0
      ? `还差 ${left} · 约 ${Math.ceil(left / gain.value)} 局`
      : `还差 ${left} · 请填写单局参考值`;
});
const action = ref("");
function reset() {
  theme.value = false;
  estimate.value = false;
}
watch(theme, (on) => {
  document.documentElement.classList.toggle("neo-forest-preview", on);
  action.value = on ? "已预览松林主题" : "已撤销主题预览";
});
watch(
  estimate,
  (on) => (action.value = on ? "估算基于手动输入" : "已关闭估算"),
);
watch(
  () => props.control.session?.phase,
  (p) => {
    if (p === "stopping" || p === "inert" || p === "fault" || p === "ready")
      reset();
  },
);
onBeforeUnmount(() =>
  document.documentElement.classList.remove("neo-forest-preview"),
);
</script>
<template>
  <section class="card tools">
    <h2>本地工具<small>无需连接游戏</small></h2>
    <label
      >松林主题预览<input type="checkbox" class="switch" v-model="theme"
    /></label>
    <label
      >图式周进度估算<input type="checkbox" class="switch" v-model="estimate"
    /></label>
    <div v-if="estimate" class="calc">
      <label
        >当前进度<input type="number" min="0" v-model.number="progress"
      /></label>
      <label
        >每周上限<input type="number" min="1" v-model.number="limit"
      /></label>
      <label
        >单局参考值<input type="number" min="0" v-model.number="gain"
      /></label>
      <output>{{ result }}</output>
    </div>
    <small aria-live="polite">{{
      action || "预览只在本页有效，离开后恢复原主题。"
    }}</small>
    <p class="diag" aria-label="会话核对">B21 · {{ sessionCheck }}</p>
    <p class="diag" aria-label="版本与协议表">B24 · {{ tableState }}</p>
    <p class="diag">
      B25 · RPG 存档导出未接入（无存档接口证据）；B26 · Steam 重启请使用启动器，
      面板不自行拉起游戏。A09 · 环境自检使用顶部环境检查按钮。
    </p>
  </section>
</template>
<style scoped>
.tools {
  display: grid;
  gap: 12px;
  min-width: 0;
}
.tools h2,
.tools label {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.tools small,
.diag {
  color: var(--muted);
  font-weight: 400;
}
.diag {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
}
.calc {
  display: grid;
  gap: 8px;
  grid-template-columns: repeat(3, minmax(0, 1fr));
}
.calc label {
  flex-direction: column;
  align-items: start;
  font-size: 12px;
  color: var(--muted);
}
.calc input {
  width: 100%;
  min-width: 0;
}
.calc output {
  grid-column: 1/-1;
  color: var(--accent);
}
:global(html.neo-forest-preview #app) {
  --bg: #10201d;
  --side: #0a1715;
  --card: #192e29;
  --hover: #284439;
  --line: #335349;
  --stroke: #426456;
  --fg: #f0faf4;
  --muted: #afc8be;
  --dim: #9bb5aa;
}
:global(html.neo-forest-preview[data-mode="light"] #app) {
  --bg: #ecf5ed;
  --side: #dfece3;
  --card: #fbfffb;
  --hover: #d2e6d9;
  --line: #cadfd0;
  --stroke: #b1ccbf;
  --fg: #172c25;
  --muted: #456357;
  --dim: #547562;
}
</style>
