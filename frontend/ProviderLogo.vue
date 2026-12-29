<script setup lang="ts">
import { computed } from "vue";
import { Cable } from "lucide-vue-next";
const props = defineProps<{ kind: string }>();
const images = import.meta.glob<string>("./assets/providers/*.svg", {
  eager: true,
  import: "default",
  query: "?url",
});
const names: Record<string, string> = {
  deepseek: "deepseek-color",
  bailian: "bailian-color",
  zhipu: "zhipu-color",
  moonshot: "moonshot",
  volc: "volcengine-color",
  minimax: "minimax-color",
  hunyuan: "hunyuan-color",
  qianfan: "baiducloud-color",
  silicon: "siliconcloud-color",
  openrouter: "openrouter-color",
  go: "opencode",
  zen: "opencode",
  "302": "ai302-color",
  aihubmix: "aihubmix-color",
  modelscope: "modelscope-color",
  openai: "openai",
  gemini: "gemini-color",
  anthropic: "anthropic",
};
const icon = computed(
  () => images["./assets/providers/" + names[props.kind] + ".svg"],
);
</script>
<template>
  <img
    v-if="icon"
    :src="icon"
    :class="['provider-logo', { monoLogo: !names[kind].endsWith('-color') }]"
    :data-brand="kind"
    alt=""
    draggable="false"
  />
  <Cable v-else aria-hidden="true" class="provider-logo" />
</template>
<style>
.provider-logo {
  flex: none;
  width: 21px;
  height: 21px;
  display: inline-block;
  object-fit: contain;
}
[data-mode="dark"] .provider-logo.monoLogo {
  filter: invert(1);
}
.mark .provider-logo {
  width: 24px;
  height: 24px;
}
</style>
