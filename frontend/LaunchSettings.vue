<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Play, Link, Copy, RotateCcw, ArrowRight } from "lucide-vue-next";
import type { Status, Action, Config } from "./bridge";
const props = defineProps<{ status: Status; form: Config; busy: boolean }>();
const emit = defineEmits<{
  act: [a: Action, args?: Record<string, unknown>];
  copy: [];
}>();
const wizard = ref(false),
  manual = ref(false);
const state = computed(() => props.status.steamState?.state || "unknown");
const stateLabel = {
  ready: "已接入",
  moved: "启动器路径已变化",
  unknown: "未检测到账号",
  conflict: "启动项已变更",
  available: "未设置",
};
watch(state, () => (wizard.value = false));
const enabled = computed(() => props.form.preload || props.form.bundles);
const both = computed(() => props.form.preload && props.form.bundles);
const fields = [
  [
    "cdn_on_launch",
    "启动前优选 CDN",
    "独立于预下载。自动写入 hosts 和缓存时长可在「资源与其他工具 → CDN 优选 → 高级设置」中调整。",
  ],
  [
    "auto_update",
    "启动前更新汉化",
    "在线来源启用后可用，手动切换汉化会暂停更新。",
  ],
  ["notice", "启动前同步公告", "更新已缓存的公告译文。"],
  ["progress_window", "独立启动窗口", "显示准备进度和游戏运行时间。"],
  ["crash_logs", "异常退出时打包日志", "仅保存到本机，可在工具页查看。"],
] as const;
function setPreload(on: boolean) {
  props.form.preload = on;
  props.form.bundles = on;
}
</script>
<template>
  <div class="flow-page">
    <div class="flow-row">
      <h1 class="grow">启动器</h1>
      <button :disabled="busy || !status.valid" @click="emit('act', 'launch')">
        <Play />启动游戏
      </button>
    </div>
    <section class="preflight">
      <svg class="layers" aria-hidden="true" viewBox="0 0 210 200" fill="none">
        <g stroke="currentColor">
          <path d="m23 136 80 38 80-38-80-39z" opacity=".2" />
          <path d="m23 120 80 38 80-38-80-39z" opacity=".4" />
          <path d="m23 103 80 38 80-38-80-39z" opacity=".6" />
          <path d="m23 86 80 38 80-38-80-39z" fill="var(--fg)" />
          <path
            d="M103 20v72m-22-22 22 22 22-22"
            stroke-width="5"
            stroke-linejoin="round"
            stroke-linecap="round"
          />
          <path
            d="M23 86v50m160-50v50m-80-11v49"
            stroke-dasharray="2 4"
            opacity=".6"
          />
        </g>
      </svg>
      <small
        >●　{{
          both
            ? "已开启"
            : enabled
              ? status.config.bundles
                ? "原设置 · 仅游戏资源"
                : "原设置 · 仅三语原文"
              : "建议开启"
        }}</small
      >
      <h2>启动前预下载</h2>
      <p>
        启动时补齐游戏资源和韩、英、日原文。<br />校验并更新游戏目录中的官方文本，保留汉化包。
      </p>
      <div class="flow-row">
        <button :disabled="busy" @click="setPreload(!both)">
          {{ both ? "关闭预下载" : enabled ? "开启两项" : "开启预下载" }}
        </button>
        <button
          class="ghost"
          v-if="enabled && !both"
          :disabled="busy"
          @click="setPreload(false)"
        >
          关闭
        </button>
        <button
          class="ghost"
          :disabled="busy || !status.valid"
          @click="emit('act', 'prepare_now')"
        >
          立即补齐<ArrowRight />
        </button>
      </div>
    </section>
    <div class="flow-row" v-if="status.bundles">
      <small class="grow"
        >资源包 · {{ status.bundles.source }} · 缺少
        {{ status.bundles.missing }} 项
        {{
          status.bundles.missing &&
          status.bundles.written == null &&
          status.bundles.bytes
            ? " · 预计 " + (status.bundles.bytes / 1048576).toFixed(1) + " MiB"
            : ""
        }}
        <template v-if="status.originals">
          <br />{{ status.originals.error || status.originals.message }}
        </template></small
      ><button
        class="text"
        :disabled="busy"
        @click="emit('act', 'bundle_scan')"
      >
        重新扫描资源
      </button>
    </div>
    <section class="card flow-block">
      <div class="flow-row">
        <h2 class="grow"><Link />从 Steam 启动时也生效</h2>
        <span class="pill">{{ stateLabel[state] }}</span>
      </div>
      <p>
        写入后，点击 Steam 的「开始游戏」会先运行
        Neo，完成准备后自动进入游戏。直接从 Neo 启动无需设置。
      </p>
      <div class="flow-row">
        <button
          v-if="state !== 'ready' && !status.steamState?.backup"
          :disabled="busy"
          @click="
            wizard = !wizard;
            manual = false;
          "
        >
          设置 Steam 启动项
        </button>
        <button
          v-if="status.steamState?.backup"
          :disabled="busy"
          @click="emit('act', 'steam_restore')"
        >
          <RotateCcw />还原启动项
        </button>
        <button
          class="text"
          @click="
            manual = !manual;
            wizard = false;
          "
        >
          {{ manual ? "收起命令" : "手动设置" }}
        </button>
      </div>
      <p v-if="state === 'moved'">
        请先还原旧启动项，再重新写入当前 Neo 路径。
      </p>
      <p v-if="state === 'conflict'">
        账号或启动项已变化，请检查原设置，Neo 不会强制覆盖。
      </p>
      <div class="wizard" v-if="wizard">
        <b>接入 Limbus Company</b>
        <ol>
          <li>
            确认最近使用的 Steam 账号
            {{
              status.steamState?.account || "（请先在 Steam 中启动过一次游戏）"
            }}。
          </li>
          <li>在 Steam 菜单中选择「退出」，等待完全退出。</li>
          <li>备份并写入启动项。重新打开 Steam 后点击「开始游戏」验证。</li>
        </ol>
        <p v-if="status.steamState?.existing">
          已有启动参数将被备份后替换，可在本页还原。
        </p>
        <button class="primary" :disabled="busy" @click="emit('act', 'steam')">
          备份并写入
        </button>
      </div>
      <div v-if="manual" class="wizard">
        <b>Steam 库 → 游戏属性 → 通用 → 启动选项</b>
        <p>保存已有参数，再粘贴下方命令。移动 Neo 后需更新路径。</p>
        <div class="flow-row">
          <input
            class="mono grow"
            readonly
            aria-label="启动命令"
            :value="status.steam"
          /><button @click="emit('copy')"><Copy />复制</button>
        </div>
      </div>
    </section>
    <section class="card flow-block more-launch">
      <h2>其他启动设置</h2>
      <label v-for="[k, title, desc] of fields" :key="k" class="flow-row"
        ><div class="grow">
          <b>{{ title }}</b>
          <p>{{ desc }}</p>
        </div>
        <input
          class="switch"
          type="checkbox"
          v-model="form[k]"
          :disabled="busy || (k === 'auto_update' && form.source === 'local')"
      /></label>
    </section>
  </div>
</template>
