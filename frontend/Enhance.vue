<script setup lang="ts">
import { computed } from "vue";
import {
  MessageSquare,
  BookOpen,
  Check,
  SlidersHorizontal,
} from "lucide-vue-next";
import { current, type Config, type Status } from "./bridge";
const props = defineProps<{
  status: Status;
  form: Config;
  applying: boolean;
  blocked: boolean;
  failure: string;
}>();
const emit = defineEmits<{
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
  <div class="flow-page enhance-flow">
    <div class="bar page-head">
      <h1 class="grow">文本增强</h1>
      <button v-if="!status.active" @click="emit('packages')">
        选择汉化包
      </button>
      <button v-else class="text" @click="emit('packages')">汉化管理</button>
    </div>
    <p role="status" aria-label="增强应用状态">
      {{ current(status) }} ·
      {{
        applying
          ? "正在从原始副本生成…"
          : failure
            ? "应用失败，" + failure
            : status.stylePending
              ? blocked
                ? "有未保存的译稿，保存后再应用增强。"
                : "等待应用，游戏退出后将自动重试。"
              : status.active
                ? "调整后自动应用，原始汉化包会保留。"
                : "偏好将用于下次安装。"
      }}
    </p>
    <div class="flow-note" v-if="report?.changed || report?.warning">
      <Check />上次应用 · {{ report.changed }} 处调整 ·
      {{ report.voices }} 条新增气泡 · {{ report.options }} 项事件说明
      {{ report.warning }}
    </div>
    <section class="card flow-block battle-options">
      <h2><SlidersHorizontal />战斗文本</h2>
      <div class="flow-grid">
        <label v-for="[key, title] in toggles" :key="key"
          ><input type="checkbox" class="switch" v-model="a[key]" />{{
            title
          }}</label
        >
        <label
          ><input
            type="checkbox"
            class="switch"
            v-model="form.highlight"
          />强调数值</label
        >
        <label
          ><input
            type="checkbox"
            class="switch"
            v-model="form.spacing"
          />整理技能排版</label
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
    <section class="card flow-block bubble-options">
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
    <section class="card flow-block event-options">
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
  </div>
</template>
