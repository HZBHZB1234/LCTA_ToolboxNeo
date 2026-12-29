<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  Package,
  Download,
  Check,
  FolderOpen,
  RotateCcw,
  Import,
  Trash2,
  ArrowLeftRight,
} from "lucide-vue-next";
import FontChooser from "./FontChooser.vue";
import { current, type Status, type Action, type Language } from "./bridge";
const props = defineProps<{ status: Status; busy?: Action }>();
const emit = defineEmits<{
  act: [a: Action, args?: Record<string, unknown>];
  modal: [open: boolean];
  settings: [];
}>();
const source = ref(props.status.config.source || "au"),
  switching = ref(false);
const sources = [
  ["au", "LCTAAU", "包含预翻译的完整汉化包"],
  ["llc", "零协会", "零协会发布的中文语言包"],
  ["ourplay", "OurPlay", "将手机端标准版转换为桌面汉化"],
  ["fun", "OurPlay 趣味", "将手机端趣味版转换为桌面汉化"],
  ["local", "本地包", "支持拖入 ZIP、7z 或已解压的语言目录"],
];
const option = computed(
  () => sources.find((o) => o[0] === source.value) || sources[0],
);
const packs = computed<Language[]>(
  () =>
    props.status.languages ??
    props.status.installed.map((id) => ({ id, label: id })),
);
const active = computed(() =>
  packs.value.find((l) => l.id === props.status.active),
);
const channel = (p: Language) =>
  sources.find((s) => s[0] === p.channel)?.[1] || "游戏目录";
watch(
  () => props.status.active,
  () => {
    switching.value = false;
    source.value = props.status.config.source;
  },
);
</script>
<template>
  <div class="flow-page package-flow">
    <div class="bar page-head">
      <div class="grow">
        <h1>汉化管理</h1>
        <p>拖入语言包、字体或游戏目录即可预览操作。</p>
      </div>
      <button
        :disabled="!!busy"
        @click="emit('act', 'folder', { id: 'packages' })"
      >
        <FolderOpen />汉化库
      </button>
    </div>
    <section class="card active-pack">
      <div class="flow-row">
        <span class="flow-icon"><Package /></span>
        <div class="grow">
          <small
            >游戏当前使用 {{ active ? " · " + channel(active) : "" }}</small
          >
          <h3>
            {{ current(status) }}
            <span class="pill" v-if="active?.enhanced">已增强</span>
          </h3>
        </div>
        <button v-if="!status.valid" @click="emit('settings')">
          设置游戏目录
        </button>
        <button
          v-else
          :disabled="!!busy || !packs.length"
          :aria-expanded="switching"
          @click="switching = !switching"
        >
          <ArrowLeftRight />切换语言包
        </button>
        <button
          class="text"
          v-if="status.active"
          :disabled="!!busy"
          @click="emit('act', 'restore')"
        >
          <RotateCcw />撤销
        </button>
      </div>
      <div v-if="switching" class="installed-list">
        <div class="flow-row" v-for="p in packs" :key="p.id">
          <button
            class="pick-pack grow"
            :disabled="!!busy || p.id === status.active"
            @click="emit('act', 'change', { id: p.id, label: p.label })"
          >
            <span class="grow"
              ><b>{{ p.label }}</b
              ><small
                >{{ channel(p) }} {{ p.enhanced ? " · 已增强" : "" }}
                {{ p.managed ? " · " + p.id.replace("Neo_", "") : "" }}</small
              ></span
            ><span v-if="p.id === status.active"><Check /> 使用中</span
            ><span v-else>切换</span>
          </button>
          <button
            v-if="p.managed && p.id !== status.active"
            class="text"
            :aria-label="'卸载 ' + p.label"
            :disabled="!!busy"
            @click="emit('act', 'remove', { id: p.id, label: p.label })"
          >
            <Trash2 />
          </button>
        </div>
      </div>
    </section>
    <section class="card flow-block">
      <h2>获取汉化<small>安装成功后与启动器同步</small></h2>
      <div class="sources">
        <button
          v-for="([key, title], index) of sources"
          :aria-label="title"
          :key="key"
          :aria-pressed="key === source"
          :disabled="!!busy"
          @click="source = key"
        >
          <span class="source-id"
            >{{ ["AU", "LLC", "OP", "OP+", "ZIP"][index]
            }}<Check v-if="key === source"
          /></span>
          <b>{{ title }}</b
          ><small>{{
            [
              "完整预翻译包",
              "中文文本",
              "手机端 · 标准版",
              "手机端 · 趣味版",
              "离线导入",
            ][index]
          }}</small>
        </button>
      </div>
      <div class="flow-row sourceAction">
        <div class="grow">
          <b :key="source" class="ink-in">{{ option[2] }}</b>
          <p>安装前自动备份，保留原语言包。</p>
        </div>
        <button
          v-if="['ourplay', 'fun'].includes(source)"
          :disabled="!!busy || !status.valid"
          @click="emit('act', 'mobile')"
        >
          转换手机 ZIP
        </button>
        <button
          v-if="source !== 'local'"
          class="primary"
          :disabled="!!busy || !status.valid"
          @click="emit('act', 'fetch', { source, label: option[1] })"
        >
          <Download />{{ busy === "fetch" ? "正在处理…" : "下载并启用" }}
        </button>
        <template v-else
          ><button
            :disabled="!!busy || !status.valid"
            @click="emit('act', 'import', { id: 'directory' })"
          >
            <FolderOpen />选择目录</button
          ><button
            class="primary"
            :disabled="!!busy || !status.valid"
            @click="emit('act', 'import')"
          >
            <Import />导入并启用
          </button></template
        >
      </div>
      <p v-if="status.coverage && ['ourplay', 'fun'].includes(source)">
        上次转换 · 手机译文 {{ status.coverage.mobile }} · 参考译文
        {{ status.coverage.reference }} · 保留原文
        {{ status.coverage.original }}
      </p>
    </section>
    <section class="card flow-row fontChoice">
      <span class="font-proof">Aa</span>
      <div class="grow">
        <b>汉化字体</b>
        <p>切换或安装时自动沿用</p>
      </div>
      <FontChooser
        :ids="status.fonts || []"
        :current="status.font?.name"
        :busy="!!busy"
        @choose="emit('act', 'font', { id: $event })"
        @modal="emit('modal', $event)"
      />
      <button :disabled="!!busy" @click="emit('act', 'font')">导入字体</button>
    </section>
  </div>
</template>
