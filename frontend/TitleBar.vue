<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { appWindow } from "./window";

const props = defineProps<{ compact?: boolean }>();
const maximized = ref(false);

async function syncMaximized() {
  if (appWindow) maximized.value = await appWindow.isMaximized();
}

onMounted(() => {
  if (props.compact || !appWindow) return;
  // Also follow system commands, including Win+Arrow and double-clicking the bar.
  window.addEventListener("resize", syncMaximized);
  void syncMaximized();
});
onBeforeUnmount(() => window.removeEventListener("resize", syncMaximized));
</script>

<template>
  <header class="titlebar" data-tauri-drag-region="deep">
    <slot />
    <div class="window-controls" role="group" aria-label="窗口控制">
      <button
        type="button"
        aria-label="最小化"
        title="最小化"
        @click="appWindow?.minimize()"
      >
        <svg viewBox="0 0 12 12"><path d="M1 6.5h10" /></svg>
      </button>
      <button
        v-if="!compact"
        type="button"
        :aria-label="maximized ? '还原' : '最大化'"
        :title="maximized ? '还原' : '最大化'"
        @click="appWindow?.toggleMaximize()"
      >
        <svg viewBox="0 0 12 12">
          <path v-if="maximized" d="M3.5 3.5v-2h7v7h-2M1.5 3.5h7v7h-7z" />
          <rect v-else x="1.5" y="1.5" width="9" height="9" rx="0.8" />
        </svg>
      </button>
      <!-- close() follows the same path as Alt+F4, including preference flushing. -->
      <button
        class="window-close"
        type="button"
        aria-label="关闭窗口"
        title="关闭窗口"
        @click="appWindow?.close()"
      >
        <svg viewBox="0 0 12 12"><path d="m1 1 10 10M11 1 1 11" /></svg>
      </button>
    </div>
  </header>
</template>

<style scoped>
.titlebar {
  grid-column: 1 / -1;
  display: flex;
  align-items: center;
  height: var(--title-height);
  user-select: none;
  flex-shrink: 0;
}
.window-controls {
  display: flex;
  margin-left: auto;
  height: 100%;
}
.window-controls button {
  width: 46px;
  border: none;
  border-radius: 0;
  background: transparent;
  color: var(--fg);
  padding: 0;
  cursor: default;
  outline-offset: -3px;
}
.window-controls svg {
  width: 12px;
  height: 12px;
  fill: none;
  stroke: currentColor;
  pointer-events: none;
}
.window-controls button:hover {
  background: var(--hover);
}
.window-controls button:active {
  background: var(--stroke);
}
.window-controls .window-close:hover {
  background: #c42b1c;
  color: white;
}
.window-controls .window-close:active {
  background: #a92316;
}
</style>
