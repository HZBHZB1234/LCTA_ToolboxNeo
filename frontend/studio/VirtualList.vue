<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

const props = defineProps<{
  count: number;
  height: number;
  current?: number;
}>();
const viewport = ref<HTMLElement>();
const top = ref(0),
  size = ref(0);
let observer: ResizeObserver | undefined;
const start = computed(() =>
  Math.max(0, Math.floor(top.value / props.height) - 4),
);
const count = computed(() =>
  Math.max(
    0,
    Math.min(
      props.count - start.value,
      Math.ceil(size.value / props.height) + 9,
    ),
  ),
);
function measure() {
  const el = viewport.value;
  if (el) {
    top.value = el.scrollTop;
    size.value = el.clientHeight;
  }
}
function reveal(index = props.current) {
  const el = viewport.value;
  if (index == null || index < 0 || !el) return;
  const y = index * props.height;
  if (y < el.scrollTop) el.scrollTop = y;
  else if (y + props.height > el.scrollTop + el.clientHeight)
    el.scrollTop = y + props.height - el.clientHeight;
  measure();
}
onMounted(() => {
  observer = new ResizeObserver(() => {
    measure();
    reveal();
  });
  observer.observe(viewport.value!);
  measure();
  reveal();
});
onBeforeUnmount(() => observer?.disconnect());
watch(
  () => props.current,
  () => reveal(),
  { flush: "post" },
);
watch(
  () => props.count,
  () => {
    measure();
    reveal();
  },
  { flush: "post" },
);
defineExpose({ reveal, focus: () => viewport.value?.focus() });
</script>
<template>
  <div class="virtual-list" ref="viewport" @scroll.passive="measure">
    <div
      class="virtual-spacer"
      :style="{ height: props.count * height + 'px' }"
    >
      <div :style="{ transform: 'translateY(' + start * height + 'px)' }">
        <div
          v-for="offset of count"
          :key="start + offset"
          :style="{ height: height + 'px' }"
        >
          <slot :position="start + offset - 1" />
        </div>
      </div>
    </div>
  </div>
</template>
