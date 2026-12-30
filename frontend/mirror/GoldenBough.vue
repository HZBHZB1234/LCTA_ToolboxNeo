<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import bough from "./bough.svg?inline";
import { renderBough } from "./bough";
import { watch } from "vue";
const props = defineProps<{ reduced?: boolean }>();

const drawing = ref<HTMLImageElement>();
const screen = ref<HTMLCanvasElement>();
const rendered = ref(false);
const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
let renderer: ReturnType<typeof renderBough>;

function render() {
  if (!screen.value || !drawing.value?.naturalWidth || renderer) return;
  renderer = renderBough(
    screen.value,
    drawing.value,
    motion.matches || !!props.reduced,
  );
  rendered.value = !!renderer;
}

function updateMotion() {
  renderer?.setReduced(motion.matches || !!props.reduced);
}
watch(() => props.reduced, updateMotion);

onMounted(() => {
  render();
  motion.addEventListener("change", updateMotion);
});

onBeforeUnmount(() => {
  motion.removeEventListener("change", updateMotion);
  renderer?.destroy();
});
</script>

<template>
  <div class="bough" aria-hidden="true">
    <img
      ref="drawing"
      :src="bough"
      width="720"
      height="480"
      alt=""
      :class="{ rendered }"
      @load="render"
    />
    <canvas ref="screen"></canvas>
  </div>
</template>

<style scoped>
.bough {
  position: absolute;
  inset: 0;
  container-type: size;
  mask-image: linear-gradient(95deg, transparent 23%, #0002 39%, #000 61%);
}
img {
  --turn: 19;
  --size: max(124cqw, 212cqh);
  position: absolute;
  max-width: none;
  width: var(--size);
  left: calc(54% - 0.33 * var(--size));
  top: calc(89% - 0.18 * var(--size));
  height: auto;
  transform: translateY(-50%) rotate(calc(var(--turn) * 1deg));
}
img.rendered {
  visibility: hidden;
}
canvas {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}
</style>
