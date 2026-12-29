<script setup lang="ts">
import { computed } from "vue";
import {
  ArrowRight,
  ArrowUpRight,
  Check,
  CircleAlert,
  FolderOpen,
  History,
  Play,
  ChevronRight,
  HardDrive,
  Cpu,
  Languages,
  RotateCcw,
  FolderCheck,
} from "lucide-vue-next";
import { current, titles, type Action, type Status } from "./bridge";
import DotMark from "./DotMark.vue";
import PixelIcon from "./PixelIcon.vue";
const props = defineProps<{
  s: Status;
  source: string;
  dark: boolean;
  busy: boolean;
  time: (at: number) => string;
}>();
const emit = defineEmits<{
  go: [index: number];
  models: [];
  game: [];
  act: [action: Action];
}>();
const shortcuts = [
  ["获取汉化", "来源与字体", 1, "folder"],
  ["翻译文本", "进入翻译工作台", 2, "language"],
  ["预下载原文", "韩文、英文与日文", "preload", "download"],
  ["文本增强", "技能与气泡样式", 3, "type"],
] as const;
const checks = computed(
  () =>
    [
      [
        HardDrive,
        "游戏目录",
        props.s.valid ? "已识别" : "需要配置",
        () => emit("game"),
      ],
      [
        Languages,
        "当前语言",
        props.s.active ? current(props.s) : "未启用",
        () => emit("go", 1),
      ],
      [Cpu, "模型服务", props.s.config.model || "未配置", () => emit("models")],
    ] as const,
);
</script>
<template>
  <div class="dashboard">
    <section class="hero">
      <DotMark :dark="dark" />
      <div class="hero-copy">
        <div class="eyebrow">
          <i class="lamp" :class="{ live: s.valid }" />{{
            s.valid ? "游戏已就绪" : "待完成设置"
          }}
        </div>
        <h1>Limbus Company</h1>
        <p v-if="s.valid" class="bar" :title="s.active">
          <span class="trim">{{ current(s) }}</span
          ><span class="slash">/</span>{{ source }}
        </p>
        <p v-else>选择游戏安装目录，开始配置汉化。</p>
        <button
          class="primary launch"
          :disabled="busy"
          @click="s.valid ? emit('act', 'launch') : emit('game')"
        >
          <Play v-if="s.valid" fill="currentColor" /><FolderOpen v-else />{{
            s.valid ? "启动游戏" : "选择游戏目录"
          }}
        </button>
      </div>
    </section>
    <section
      v-if="s.valid && (!s.config.configured || s.canUndo)"
      class="setup bar"
    >
      <FolderCheck />
      <div class="grow">
        <b>{{ s.canUndo ? "已启用推荐配置" : "已识别游戏目录" }}</b>
        <p class="trim mono" :title="s.config.game">{{ s.config.game }}</p>
      </div>
      <button
        v-if="s.canUndo"
        :disabled="busy"
        @click="emit('act', 'undo_setup')"
      >
        <RotateCcw />撤销推荐配置
      </button>
      <template v-else
        ><button class="text" @click="emit('go', 1)">自己选择</button>
        <button
          class="secondary"
          :disabled="busy"
          @click="emit('act', 'setup')"
        >
          一键启用 LCTAAU<ArrowRight /></button
      ></template>
    </section>
    <h2>快捷操作</h2>
    <section class="quick">
      <button
        v-for="[title, desc, action, icon] in shortcuts"
        :key="title"
        @click="
          typeof action === 'number' ? emit('go', action) : emit('act', action)
        "
      >
        <PixelIcon :name="icon" />
        <span class="quick-copy"
          ><b>{{ title }}</b
          ><small>{{ desc }}</small></span
        ><ArrowUpRight />
      </button>
    </section>
    <div class="cols">
      <section>
        <h2>环境状态</h2>
        <div class="rows flat">
          <button
            v-for="[icon, label, value, select] in checks"
            :key="label"
            @click="select"
          >
            <component :is="icon" /><span>{{ label }}</span
            ><small class="trim" :title="value">{{ value }}</small
            ><ChevronRight />
          </button>
        </div>
      </section>
      <section>
        <h2>
          最近活动<button class="text" @click="emit('go', 6)">
            查看全部<ArrowRight />
          </button>
        </h2>
        <div class="rows flat">
          <div v-if="!s.history.length" class="blank">
            <History />
            <p>完成的任务会显示在这里</p>
          </div>
          <button
            v-for="(t, i) in s.history.slice(0, 3)"
            :key="i"
            :title="t.message"
            @click="emit('go', 6)"
          >
            <Check v-if="t.ok" class="good" /><CircleAlert
              v-else
              class="danger"
            />{{ titles[t.name as Action] || t.name }}
            <small class="mono">{{ time(t.at) }}</small>
          </button>
        </div>
      </section>
    </div>
  </div>
</template>
