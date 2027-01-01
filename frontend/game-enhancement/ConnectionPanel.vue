<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  ChevronDown,
  FolderOpen,
  Gamepad2,
  Keyboard,
  Pause,
  Play,
  TriangleAlert,
} from "lucide-vue-next";
import type { Page } from "./bridge";
import { errorText } from "./options";

const props = defineProps<{
  page: Page;
  busy: boolean;
  checkDirectory: boolean;
}>();
const emit = defineEmits<{
  consent: [enabled: boolean];
  hotkey: [enabled: boolean];
  pause: [paused: boolean];
  settings: [];
}>();
const expanded = ref(false);
watch(
  () => props.checkDirectory,
  (needed) => {
    if (needed) expanded.value = true;
  },
);
const session = computed(() => props.page.session);
const env = computed(() => props.page.environment);
const hotkey = computed(() => props.page.hotkey);
const hotkeyFailed = computed(
  () => hotkey.value.enabled && !hotkey.value.registered,
);
const failure = computed(() =>
  session.value.phase === "failed" ? session.value.error : null,
);
const phases = {
  notRunning: "游戏未运行",
  waitingConsent: "等待允许连接",
  waitingForLoader: "等待 PortableLethe 启动",
  waitingForMode: "等待 PortableLethe 就绪",
  connecting: "正在连接游戏",
  connected: "游戏已连接",
  paused: "增强已暂停",
  stopping: "正在关闭增强",
  stopped: "增强已关闭",
  failed: "连接失败",
};
const subtitle = computed(() => {
  if (!env.value.gameValid) return "请先在设置中选择游戏目录。";
  if (!env.value.nativeAvailable) return "增强组件不可用，请重新安装工具箱。";
  switch (session.value.phase) {
    case "connected":
      return "Limbus Company";
    case "paused":
      return "更改会在恢复后生效。";
    case "waitingForLoader":
      return "若已进入游戏，请更新 PortableLethe 后重启游戏。";
    case "waitingForMode":
      return "选择启动模式并完成加载后将自动连接。";
    case "connecting":
      return "正在等待游戏就绪…";
    case "stopping":
      return "正在恢复游戏设置…";
    case "stopped":
      if (session.value.stopErrors.length) return "部分设置可能未还原。";
      if (session.value.restoreReceived) return "已恢复游戏设置。";
      break;
    case "failed":
      return "请检查游戏状态后重试。";
  }
  return props.page.realEnabled
    ? "启动游戏后将自动连接。"
    : "允许后，工具箱会在游戏运行时自动连接。";
});
// Keep the confirmed state visible until the command completes.
function toggle(event: Event, name: "consent" | "hotkey") {
  const input = event.target as HTMLInputElement;
  input.checked = !input.checked;
  if (name === "consent") emit("consent", !input.checked);
  else emit("hotkey", !input.checked);
}
</script>
<template>
  <section
    class="ge-connection"
    aria-label="游戏连接"
    :data-phase="session.phase"
  >
    <div class="ge-overview">
      <span class="ge-signal"><Gamepad2 /></span>
      <div class="grow">
        <strong role="status"
          ><i />{{
            env.gameValid ? phases[session.phase] : "未找到游戏"
          }}</strong
        >
        <p>{{ subtitle }}</p>
      </div>
      <button v-if="!env.gameValid" @click="emit('settings')">前往设置</button>
      <button
        v-if="
          session.active &&
          (session.phase === 'connected' || session.phase === 'paused')
        "
        :disabled="busy"
        @click="emit('pause', session.phase !== 'paused')"
      >
        <Play v-if="session.phase === 'paused'" /><Pause v-else />
        {{ session.phase === "paused" ? "恢复" : "暂停" }}
      </button>
      <label
        >允许连接游戏
        <input
          type="checkbox"
          class="switch"
          role="switch"
          :disabled="busy || (!env.gameValid && !page.realEnabled)"
          :checked="page.realEnabled"
          @change="toggle($event, 'consent')"
        />
      </label>
      <button
        class="text ge-toggle"
        :aria-expanded="expanded"
        aria-controls="ge-connection-more"
        title="连接设置与快捷键"
        aria-label="连接设置与快捷键"
        @click="expanded = !expanded"
      >
        <ChevronDown />
      </button>
    </div>
    <div v-show="expanded" id="ge-connection-more">
      <div class="bar">
        <FolderOpen /><b>游戏目录</b>
        <span class="grow" dir="auto">{{ env.gameDir || "未设置" }}</span>
        <button class="text" @click="emit('settings')">更改目录</button>
      </div>
      <div class="bar">
        <Keyboard /><b class="grow">紧急关闭</b>
        <kbd>{{ hotkey.combination }}</kbd>
        <label
          >全局快捷键
          <input
            type="checkbox"
            class="switch"
            role="switch"
            :disabled="busy"
            :checked="hotkey.enabled"
            @change="toggle($event, 'hotkey')"
          />
        </label>
      </div>
      <p>紧急关闭会断开连接并重置修改和安全设置。已执行的操作可能无法撤销。</p>
    </div>
    <p v-if="failure" class="ge-key-error ge-failure" role="alert">
      <TriangleAlert />
      <span>
        {{ errorText(failure) }}
        <span class="ge-error-code"
          >错误码 <code>{{ failure.code }}</code></span
        >
        <span v-if="failure.status != null" class="ge-error-code"
          >状态码 <code>{{ failure.status }}</code></span
        >
      </span>
    </p>
    <p v-if="hotkeyFailed" class="ge-key-error">
      <TriangleAlert />{{
        hotkey.reason?.match(/冲突|占用/)
          ? "全局快捷键已被占用"
          : "全局快捷键不可用"
      }}，请使用「紧急关闭」按钮。
    </p>
  </section>
</template>
