<script setup lang="ts">
import { computed } from "vue";
import { CircleAlert } from "lucide-vue-next";
import type { FeatureId } from "./bridge";
import { reason, type RowInfo } from "./options";

const props = defineProps<{
  id: FeatureId;
  title: string;
  hint?: string;
  info: RowInfo;
}>();
const issues = computed(() => {
  const { errors, receipt } = props.info;
  return [
    ...new Set(receipt?.error ? [...errors, reason(receipt.error)] : errors),
  ];
});
</script>
<template>
  <div class="ge-row" :data-feature="id">
    <div class="ge-label">
      <b>{{ title }}</b>
      <p v-if="hint">{{ hint }}</p>
      <small v-if="info.saved || info.active" class="ge-difference">
        <span v-if="info.saved" :title="'上次保存为' + info.saved">未保存</span>
        <span v-if="info.active" :title="'游戏中为' + info.active">待应用</span>
      </small>
    </div>
    <div class="ge-controls"><slot /></div>
    <slot name="extra" />
    <p v-for="issue in issues" :key="issue" class="ge-error ge-feedback">
      <CircleAlert />{{ issue }}
    </p>
  </div>
</template>
