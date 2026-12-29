<script setup lang="ts">
import WindowControls from "./WindowControls.vue";
import { appWindow } from "./window";
const props = defineProps<{ compact?: boolean }>();
const emit = defineEmits<{ close: []; error: [message: string] }>();
// Both the system close command and our X go through the native close handler.
// The launcher fades out before requesting a hide or cancellation.
async function close() {
  if (props.compact || !appWindow) return emit("close");
  try {
    await appWindow.close();
  } catch (error) {
    emit("error", String(error));
  }
}
</script>
<template>
  <header class="titlebar" data-tauri-drag-region="deep">
    <slot />
    <WindowControls
      :compact="compact"
      @close="close"
      @error="emit('error', $event)"
    />
  </header>
</template>
