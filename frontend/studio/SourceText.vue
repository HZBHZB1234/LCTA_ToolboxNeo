<script setup lang="ts">
import { computed } from "vue";
import { Copy, Plus, ArrowDownRight } from "lucide-vue-next";
import type { Row } from "../bridge";
import { original } from "./session";

const props = defineProps<{
  row: Row;
  language: string;
  glossary?: Record<string, string>;
  busy: boolean;
}>();
const emit = defineEmits<{
  insert: [text: string];
  notify: [message: string, bad?: boolean];
}>();
const entries = computed(() => {
  const order = ["kr", "jp", "en"] as const;
  return order
    .filter((k) => props.row[k])
    .sort(
      (a, b) => Number(b === props.language) - Number(a === props.language),
    );
});
const tags = computed(() => [
  ...new Set(
    original(props.row).match(
      /\[[A-Za-z0-9_:.-]+\]|<\/?[^<>\n]+>|\{\{?[^{}\n]+\}?\}|\\n/g,
    ) ?? [],
  ),
]);
const terms = computed(() => Object.entries(props.row.hints ?? {}));
async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    emit("notify", "原文已复制");
  } catch {
    emit("notify", "无法访问剪贴板，请选中文字复制", true);
  }
}
</script>
<template>
  <div class="sources-text">
    <section
      v-for="(key, n) in entries"
      :key="key"
      class="parallel-text"
      :class="{ lead: n === 0 }"
    >
      <div class="language-head">
        <span class="code">{{ key.toUpperCase() }}</span>
        <span>{{ { kr: "韩文", jp: "日文", en: "英文" }[key] }}</span>
        <button
          class="text"
          :title="'复制' + key.toUpperCase() + ' 原文'"
          :aria-label="'复制' + key.toUpperCase() + ' 原文'"
          @click="copy(row[key])"
        >
          <Copy />
        </button>
      </div>
      <p :lang="key === 'kr' ? 'ko' : key === 'jp' ? 'ja' : 'en'" dir="auto">
        {{ row[key] }}
      </p>
    </section>
    <section v-if="tags.length || terms.length" class="lexicon">
      <div class="bar"><b>标签与术语</b><small>点击插入</small></div>
      <div class="tags" v-if="tags.length">
        <button
          v-for="tag in tags"
          :key="tag"
          :disabled="busy"
          :title="'插入 ' + tag"
          @pointerdown.prevent
          @click="emit('insert', tag)"
        >
          <span>{{ tag }}</span
          ><small v-if="glossary?.[tag.slice(1, -1)]">{{
            glossary[tag.slice(1, -1)]
          }}</small
          ><Plus />
        </button>
      </div>
      <div class="terms" v-if="terms.length">
        <button
          v-for="[src, target] in terms"
          :key="src"
          :disabled="busy"
          @pointerdown.prevent
          @click="emit('insert', target)"
          :title="'插入 ' + target"
        >
          <span>{{ src }}</span
          ><ArrowDownRight /><b>{{ target }}</b
          ><Plus />
        </button>
      </div>
    </section>
  </div>
</template>
