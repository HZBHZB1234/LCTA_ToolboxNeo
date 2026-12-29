<script setup lang="ts">
import { computed } from "vue";
import {
  Sparkles,
  MessageSquare,
  BookOpen,
  Check,
  SlidersHorizontal,
} from "lucide-vue-next";
import { current, type Config, type Status, type Action } from "./bridge";
const props = defineProps<{ status: Status; form: Config; busy: boolean }>();
const emit = defineEmits<{
  act: [a: Action, args?: Record<string, unknown>];
  packages: [];
}>();
const a = computed(() => props.form.style);
const report = computed(
  () =>
    props.status.languages?.find((p) => p.id === props.status.active)?.report,
);
const toggles = [
  ["details", "技能、硬币与被动"],
  ["gifts", "E.G.O 饰品描述"],
  ["buffs", "Buff 与战斗关键词"],
  ["ego", "E.G.O 名称渐变"],
  ["replacements", "简写比较符号"],
  ["skills", "技能名称罪孽渐变"],
] as const;
</script>
<template>
  <div class="flow-page">
    <div class="flow-row">
      <h1 class="grow">文本增强</h1>
      <button :disabled="busy" @click="emit('act', 'save', { config: form })">
        保存偏好
      </button>
      <button
        v-if="status.active"
        class="primary"
        :disabled="busy"
        @click="emit('act', 'enhance', { config: form })"
      >
        <Sparkles />应用到当前汉化</button
      ><button v-else @click="emit('packages')">选择汉化包</button>
    </div>
    <p>{{ current(status) }} · 从原始副本重新生成，未选中的效果会移除。</p>
    <div class="flow-note" v-if="report?.changed || report?.warning">
      <Check />上次应用 · {{ report.changed }} 处调整 ·
      {{ report.voices }} 条新增气泡 · {{ report.options }} 项事件说明
      {{ report.warning }}
    </div>
    <section class="card flow-block">
      <h2><SlidersHorizontal />战斗文本</h2>
      <div class="flow-grid">
        <label v-for="[key, title] in toggles" :key="key"
          ><input type="checkbox" v-model="a[key]" />{{ title }}</label
        >
        <label
          ><input type="checkbox" v-model="form.highlight" />强调数值</label
        >
        <label
          ><input type="checkbox" v-model="form.spacing" />整理技能排版</label
        >
      </div>
      <label class="flow-row" v-if="a.skills || a.ego"
        >名称渐变强度
        <input
          type="range"
          min="1"
          max="10"
          v-model.number="a.skill_rate"
        /><output>{{ (a.skill_rate / 10).toFixed(1) }}</output></label
      >
      <div class="style-preview">
        <small>样式预览</small
        ><span
          :class="{ tinted: a.skills }"
          :style="{ '--rate': Math.round(400 / a.skill_rate) + '%' }"
          >重燃一击</span
        ><span
          >对<span :class="{ marked: a.details }">目标</span>施加
          <span :class="{ bold: form.highlight }">3</span> 层<span
            :class="{ marked: a.details }"
            >烧伤</span
          >{{ form.spacing ? "(每回合1次)" : "（每回合1次）" }}</span
        >
      </div>
    </section>
    <section class="card flow-block">
      <div class="flow-row">
        <h2 class="grow"><MessageSquare />战斗气泡</h2>
        <select aria-label="气泡颜色" v-model="a.bubble">
          <option value="original">跟随汉化包</option>
          <option value="plain">无色</option>
          <option value="color">角色配色</option>
          <option value="gradient">角色渐变</option>
        </select>
      </div>
      <label class="flow-row" v-if="a.bubble === 'gradient'"
        >气泡渐变强度
        <input
          type="range"
          min="1"
          max="10"
          v-model.number="a.bubble_rate"
        /><output>{{ (a.bubble_rate / 10).toFixed(1) }}</output></label
      >
      <label class="flow-row"
        ><div class="grow">
          <b>从人格语音补充气泡</b>
          <p>复用当前汉化中的战斗与判定台词，保留已有译文。</p>
        </div>
        <input type="checkbox" class="switch" v-model="a.voices"
      /></label>
    </section>
    <section class="card flow-block">
      <h2><BookOpen />事件与加载</h2>
      <label class="flow-row"
        ><div class="grow">
          <b>事件判定与奖励说明</b>
          <p>读取本机游戏静态表。无法核实的结果保留原说明。</p>
        </div>
        <input type="checkbox" class="switch" v-model="a.events"
      /></label>
      <label class="flow-row split"
        ><div class="grow">
          <b>零协会加载提示</b>
          <p>在战斗提示后追加零协会工具箱的短句，离线可用。</p>
        </div>
        <input type="checkbox" class="switch" v-model="a.tips"
      /></label>
    </section>
    <details class="card">
      <summary>高级设置 · 本地文本替换</summary>
      <p>可选用自己的 JSON 规则调整用语或沿用旧译。仅处理本地副本。</p>
      <div class="flow-row">
        <label class="grow"
          ><input
            type="checkbox"
            :disabled="!status.localRules"
            v-model="a.custom_rules"
          />
          {{ status.localRules || "尚未导入规则" }}</label
        >
        <button :disabled="busy" @click="emit('act', 'import_rules')">
          {{ status.localRules ? "更换规则" : "导入规则" }}
        </button>
      </div>
    </details>
  </div>
</template>
