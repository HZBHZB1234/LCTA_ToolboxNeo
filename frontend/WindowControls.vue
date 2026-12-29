<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { Minus, Square, Copy, X } from "lucide-vue-next";
import { appWindow, desktop } from "./window";
const props = defineProps<{ compact?: boolean }>();
const emit = defineEmits<{ close: []; error: [message: string] }>();
const maximized = ref(false);
const edges = [
  "North",
  "South",
  "East",
  "West",
  "NorthEast",
  "NorthWest",
  "SouthEast",
  "SouthWest",
] as const;
let closed = false,
  queued = 0;
async function check() {
  if (!desktop || props.compact || closed) return;
  try {
    maximized.value = await appWindow!.isMaximized();
  } catch {}
}
function queueCheck() {
  clearTimeout(queued);
  queued = window.setTimeout(check, 80);
}
function resize(e: MouseEvent, edge: (typeof edges)[number]) {
  if (e.button !== 0 || maximized.value) return;
  e.preventDefault();
  appWindow
    ?.startResizeDragging(edge)
    .catch((err) => emit("error", String(err)));
}
async function control(which: "minimize" | "toggleMaximize") {
  try {
    await appWindow?.[which]();
    if (which === "toggleMaximize") queueCheck();
  } catch (e) {
    emit("error", String(e));
  }
}
onMounted(() => {
  if (desktop && !props.compact) {
    check();
    window.addEventListener("resize", queueCheck);
  }
});
onBeforeUnmount(() => {
  closed = true;
  clearTimeout(queued);
  window.removeEventListener("resize", queueCheck);
});
</script>
<template>
  <div class="window-controls" role="group" aria-label="窗口控制">
    <button title="最小化" aria-label="最小化" @click="control('minimize')">
      <Minus />
    </button>
    <button
      v-if="!compact"
      :aria-label="maximized ? '还原窗口' : '最大化'"
      :title="maximized ? '还原' : '最大化'"
      @click="control('toggleMaximize')"
    >
      <Copy v-if="maximized" class="restore" /><Square v-else />
    </button>
    <button
      class="quit"
      title="关闭窗口"
      aria-label="关闭窗口"
      @click="emit('close')"
    >
      <X />
    </button>
  </div>
  <Teleport v-if="desktop && !compact && !maximized" to="body">
    <div
      v-for="edge in edges"
      :key="edge"
      :class="['size-edge', edge]"
      @mousedown="resize($event, edge)"
      aria-hidden="true"
    />
  </Teleport>
</template>
