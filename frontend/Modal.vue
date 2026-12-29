<script setup lang="ts">
import { X } from "lucide-vue-next";
import Overlay from "./Overlay.vue";
defineProps<{
  open: boolean;
  title: string;
  wide?: boolean;
  locked?: boolean;
  plain?: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
</script>
<template>
  <Overlay :open="open" :label="title" :locked="locked" @close="emit('close')">
    <section class="modal" :class="{ wide }">
      <div v-if="!plain" class="bar dialog-top">
        <h2 class="grow trim">{{ title }}</h2>
        <button
          class="text"
          :disabled="locked"
          title="关闭"
          aria-label="关闭"
          @click="emit('close')"
        >
          <X />
        </button>
      </div>
      <slot />
    </section>
  </Overlay>
</template>
