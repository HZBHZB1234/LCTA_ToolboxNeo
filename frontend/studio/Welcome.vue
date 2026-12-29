<script setup lang="ts">
import {
  FolderOpen,
  BookOpen,
  FlaskConical,
  Files,
  FolderSearch,
  ScanLine,
  Database,
  History,
  RotateCcw,
  ChevronRight,
} from "lucide-vue-next";
import type { Action, Status } from "../bridge";
defineProps<{ status: Status; busy: boolean; current?: boolean }>();
const emit = defineEmits<{
  act: [action: Action, args?: Record<string, unknown>];
  scan: [];
  batch: [];
}>();
</script>
<template>
  <div class="welcome-grid">
    <section class="opening">
      <svg
        class="pages-symbol"
        viewBox="0 0 96 76"
        fill="none"
        aria-hidden="true"
      >
        <g
          fill="var(--selected)"
          stroke="currentColor"
          stroke-width="2"
          stroke-linejoin="round"
        >
          <path
            d="M11 16H50L60 26V67H11Z"
            transform="rotate(-10 35 45)"
            opacity=".4"
          />
          <path d="M23 9H60L72 21V61H23Z" opacity=".7" />
          <path d="M39 16H73L86 29V69H39Z" fill="var(--card)" />
          <path d="M73 17V30H85M47 38H77M47 45H70M47 52H60" />
        </g>
        <path d="M20 30H45V55H20Z" fill="currentColor" />
        <path
          d="M32.5 35V50M25 42.5H40"
          stroke="var(--card)"
          stroke-width="2.5"
        />
      </svg>
      <h2>
        {{
          current
            ? "打开另一份原文"
            : status.project
              ? "继续上次工作"
              : "从一份游戏原文开始"
        }}
      </h2>
      <p>
        拖入 KR、JP 或 EN 的 JSON 文件，<br />自动对齐其他语种和已安装的术语。
      </p>
      <div class="bar">
        <button
          v-if="status.project && !current"
          class="primary"
          :disabled="busy"
          @click="emit('act', 'project')"
        >
          <BookOpen />继续上次工作
        </button>
        <button
          :class="{ primary: !status.project || current }"
          :disabled="busy"
          @click="emit('act', 'open')"
        >
          <FolderOpen />打开原文
        </button>
      </div>
      <button class="text demo" :disabled="busy" @click="emit('act', 'demo')">
        <FlaskConical />试用技能示例
      </button>
    </section>
    <section class="open-options">
      <h2>文件与任务</h2>
      <div class="rows">
        <button
          v-if="status.previous"
          :disabled="busy"
          @click="emit('act', 'previous')"
        >
          <RotateCcw /><span>切换至上一份草稿</span><ChevronRight />
        </button>
        <button
          v-if="status.cache"
          :disabled="busy"
          @click="emit('act', 'open', { id: 'cache' })"
        >
          <Database /><span
            >缓存原文<small class="trim">{{ status.cache }}</small></span
          ><ChevronRight />
        </button>
        <button
          v-if="status.resumable"
          :disabled="busy"
          @click="emit('act', 'batch', { id: 'resume', online: true })"
        >
          <History /><span>继续任务<small>从上次中断的位置继续</small></span
          ><ChevronRight />
        </button>
        <button :disabled="busy" @click="emit('scan')">
          <ScanLine /><span
            >增量补译<small>{{
              status.active ? "扫描缺失和变更条目" : "启用中文语言包后可扫描"
            }}</small></span
          ><ChevronRight />
        </button>
        <button
          :disabled="busy"
          @click="emit('act', 'batch', { id: 'directory', online: true })"
        >
          <FolderSearch /><span
            >选择目录<small>批量翻译目录下的游戏文本</small></span
          ><ChevronRight />
        </button>
        <button
          :disabled="busy || !status.valid"
          @click="emit('act', 'batch', { id: 'full', online: true })"
        >
          <Files /><span
            >全量翻译<small>{{
              status.valid ? "翻译全部游戏原文" : "需要先配置游戏目录"
            }}</small></span
          ><ChevronRight />
        </button>
      </div>
    </section>
  </div>
</template>
