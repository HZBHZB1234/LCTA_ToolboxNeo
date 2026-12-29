<script setup lang="ts">
import { activate, deactivate } from "./layers";
import { ref, nextTick, watch } from "vue";
import { X } from "lucide-vue-next";
const props = defineProps<{
  open: boolean;
  title: string;
  wide?: boolean;
  locked?: boolean;
  plain?: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
const box = ref<HTMLElement>();
let last: HTMLElement | null;
function close() {
  if (!props.locked) emit("close");
}
watch(
  () => props.open,
  async (value) => {
    if (value) {
      last = document.activeElement as HTMLElement | null;
      await nextTick();
      (
        box.value?.querySelector<HTMLElement>("[autofocus]") || box.value
      )?.focus();
    } else {
      const previous = last;
      await nextTick();
      if (
        previous?.isConnected &&
        !document.querySelector(".scrim:not(.modal-leave-active)")
      )
        previous.focus({ preventScroll: true });
    }
  },
);
function trap(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.stopPropagation();
    close();
  }
  if (e.key !== "Tab" || !box.value) return;
  const items = [
    ...box.value.querySelectorAll<HTMLElement>(
      'button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),[tabindex="0"]',
    ),
  ].filter((n) => n.getClientRects().length);
  if (!items.length) {
    e.preventDefault();
    return;
  }
  const at = items.indexOf(document.activeElement as HTMLElement);
  if (
    at < 0 ||
    (!e.shiftKey && at === items.length - 1) ||
    (e.shiftKey && at === 0)
  ) {
    e.preventDefault();
    items[e.shiftKey ? items.length - 1 : 0].focus();
  }
}
</script>
<template>
  <Teleport to="body">
    <Transition
      name="modal"
      @before-leave="deactivate"
      @before-enter="activate"
    >
      <div class="scrim" v-if="open" @mousedown.self="close" @keydown="trap">
        <section
          ref="box"
          class="modal card"
          :class="{ wide }"
          role="dialog"
          tabindex="-1"
          aria-modal="true"
          :aria-label="title"
        >
          <div v-if="!plain" class="bar dialog-top">
            <b class="grow trim">{{ title }}</b>
            <button
              class="text icon"
              :disabled="locked"
              title="关闭"
              aria-label="关闭"
              @click="close"
            >
              <X />
            </button>
          </div>
          <slot />
        </section>
      </div>
    </Transition>
  </Teleport>
</template>
