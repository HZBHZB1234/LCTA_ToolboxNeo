<script setup lang="ts">
import { onBeforeUnmount, ref, nextTick } from "vue";
import { activate, deactivate, register, unregister } from "./layers";
const props = defineProps<{
  open: boolean;
  label: string;
  variant?: string;
  locked?: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
const surface = ref<HTMLDialogElement>();
let pressedOutside = false;
let previous: HTMLElement | null = null;
function press(e: PointerEvent) {
  pressedOutside = e.target === e.currentTarget;
}
function close() {
  if (!props.locked) emit("close");
}
const focusable =
  'button:enabled, input:enabled, textarea:enabled,select:enabled,a[href],[tabindex="0"]';
function keyboard(e: KeyboardEvent) {
  const dialog = surface.value;
  if (!dialog?.open || !props.open || e.isComposing) return;
  if (e.key === "Escape") {
    e.preventDefault();
    e.stopPropagation();
    close();
    return;
  }
  if (e.key !== "Tab") return;
  const items = [...dialog.querySelectorAll<HTMLElement>(focusable)].filter(
    (n) => n.getClientRects().length > 0 && !n.closest("[inert]"),
  );
  const at = items.indexOf(document.activeElement as HTMLElement);
  if (at < 0 || (e.shiftKey ? at === 0 : at === items.length - 1)) {
    e.preventDefault();
    (items[e.shiftKey ? items.length - 1 : 0] ?? dialog).focus();
  }
}
function enter(element: Element) {
  const dialog = element as HTMLDialogElement;
  activate(dialog);
  previous = document.activeElement as HTMLElement | null;
  // Keep the frameless window buttons usable. The workspace behind this
  // dialog is inert, and keyboard navigation stays inside the open surface.
  if (!dialog.open) dialog.show();
  register(dialog);
  dialog.addEventListener("keydown", keyboard);
  nextTick(() => {
    if (!dialog.open || dialog.contains(document.activeElement)) return;
    (dialog.querySelector<HTMLElement>("[autofocus]") ?? dialog).focus({
      preventScroll: true,
    });
  });
}
function leave(element: Element) {
  const dialog = element as HTMLDialogElement;
  dialog.removeEventListener("keydown", keyboard);
  unregister(dialog);
  dialog.close();
  deactivate(dialog);
  const target = previous;
  nextTick(() => {
    if (target?.isConnected && !document.querySelector("dialog[open]"))
      target.focus({ preventScroll: true });
  });
}
onBeforeUnmount(() => {
  if (surface.value?.open) leave(surface.value);
});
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
        @cancel.prevent="close"
        @pointerdown="press"
        @click.self="pressedOutside && close()"
      >
        <slot />
      </dialog>
    </Transition>
  </Teleport>
</template>
