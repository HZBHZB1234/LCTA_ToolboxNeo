<script setup lang="ts">
import type { FeatureId } from "./bridge";
import { reason, type RowInfo } from "./options";
defineProps<{ id: FeatureId; title: string; hint: string; info: RowInfo }>();
</script>
<template>
  <div class="ge-row" :data-feature="id">
    <div class="ge-label">
      <b>{{ title }}</b> <small class="mono">{{ id }}</small>
      <p>{{ hint }}</p>
      <small v-if="info.saved || info.active" class="ge-difference">
        <span v-if="info.saved">已保存 {{ info.saved }}</span>
        <span v-if="info.active">会话 {{ info.active }}</span>
      </small>
    </div>
    <div class="ge-controls"><slot /></div>
    <div v-if="info.receipt || info.errors.length" class="ge-feedback">
      <p v-for="message of info.errors" :key="message" class="ge-error">
        {{ message }}
      </p>
      <p v-if="info.receipt" :class="{ 'ge-error': info.receipt.error }">
        回执 ·
        {{ info.receipt.error ? reason(info.receipt.error) : "无错误" }} · 命中
        {{ info.receipt.hits }} 次
        <template v-if="info.receipt.value != null">
          · 返回值 {{ JSON.stringify(info.receipt.value) }}</template
        >
        <template v-if="info.receipt.message">
          · {{ info.receipt.message }}</template
        >
      </p>
    </div>
  </div>
</template>
