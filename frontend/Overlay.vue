<script setup lang="ts">
import { onBeforeUnmount, ref } from "vue";

defineProps<{ open: boolean; label: string; variant?: string }>();
const emit = defineEmits<{ close: [] }>();
const surface = ref<HTMLDialogElement>();
let pressedOutside = false;
function press(event: PointerEvent) {
  pressedOutside = event.target === event.currentTarget;
}
function enter(element: Element) {
  const dialog = element as HTMLDialogElement;
  if (!dialog.open) dialog.showModal();
}
function leave(element: Element) {
  const dialog = element as HTMLDialogElement;
  // Release focus immediately. CSS keeps the departing frame passively visible.
  dialog.close();
  dialog.inert = true;
  dialog.setAttribute("aria-hidden", "true");
}
onBeforeUnmount(() => surface.value?.close());
</script>
<template>
  <Teleport to="body">
    <Transition name="veil" appear @enter="enter" @before-leave="leave">
      <dialog
        v-if="open"
        ref="surface"
        class="scrim"
        :class="variant"
        :aria-label="label"
        aria-modal="true"
        @cancel.prevent="emit('close')"
        @pointerdown="press"
        @click.self="pressedOutside && emit('close')"
      >
        <slot />
      </dialog>
    </Transition>
  </Teleport>
</template>
