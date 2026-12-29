<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import {
  ArrowDownToLine,
  Check,
  CheckCircle2,
  CircleAlert,
  Copy,
  Eye,
  EyeOff,
  PencilLine,
  RefreshCcw,
  RotateCcw,
  ArrowRight,
} from "lucide-vue-next";
import type { Row } from "../bridge";
import { type Studio, original } from "./session";
const props = defineProps<{
  studio: Studio;
  row: Row;
  busy: boolean;
  glossary?: Record<string, string>;
  saving: boolean;
}>();
const emit = defineEmits<{
  save: [advance: boolean];
  translate: [];
  notify: [message: string, bad?: boolean];
}>();
const { state, drafts } = props.studio;
const editor = ref<HTMLTextAreaElement>();
const showPreview = ref(true);
const draft = computed({
  get: () => drafts.get(state.index) ?? props.row.cn ?? "",
  set: (text) => props.studio.set(state.index, text),
});
const dirty = computed(() => drafts.has(state.index));
const preview = computed(() =>
  draft.value
    .split(/(\[[A-Za-z0-9_:.-]+\]|<\/?[^<>\n]+>|\{\{?[^{}\n]+\}?\}|\\n)/g)
    .map((text, i) => {
      const term = text.startsWith("[")
        ? props.glossary?.[text.slice(1, -1)]
        : undefined;
      return { text, tag: i % 2 !== 0, term };
    }),
);
const count = computed(() => Array.from(draft.value).length);
const valid = computed(
  () => !dirty.value && !!props.row.cn && !props.row.issues.length,
);
function focus() {
  editor.value?.focus({ preventScroll: true });
}
function insert(text: string) {
  const el = editor.value;
  if (!el || props.busy) return;
  focus();
  el.setRangeText(text, el.selectionStart, el.selectionEnd, "end");
  draft.value = el.value;
}
function revert() {
  draft.value = props.row.cn ?? "";
  focus();
}
function fromOriginal() {
  if (!draft.value) draft.value = original(props.row);
  else insert(original(props.row));
  focus();
}
async function copy() {
  try {
    await navigator.clipboard.writeText(draft.value);
    emit("notify", "译文已复制");
  } catch {
    emit("notify", "复制失败，请选中文字复制", true);
  }
}
watch(
  () => state.index,
  () =>
    nextTick(() => {
      if (!editor.value) return;
      editor.value.scrollTop = 0;
      editor.value.setSelectionRange(0, 0);
    }),
);
defineExpose({ insert, focus });
</script>
<template>
  <section class="translation">
    <div class="translation-head bar">
      <span class="code">ZH</span><b>中文译稿</b>
      <span class="grow trim">{{ dirty ? "编辑中" : row.method }}</span>
      <button
        class="text"
        title="插入原文"
        aria-label="插入原文"
        :disabled="busy"
        @click="fromOriginal"
      >
        <ArrowDownToLine />
      </button>
      <button
        class="text"
        title="还原为已保存内容"
        aria-label="还原为已保存内容"
        :disabled="busy || !dirty"
        @click="revert"
      >
        <RotateCcw />
      </button>
      <button
        class="text"
        title="复制译文"
        aria-label="复制译文"
        :disabled="!draft"
        @click="copy"
      >
        <Copy />
      </button>
    </div>
    <div class="writing" :class="{ dirty }">
      <textarea
        ref="editor"
        aria-label="中文译稿"
        v-model="draft"
        rows="4"
        :readonly="busy"
        spellcheck="false"
        placeholder="输入译文，保留标签与关键词空格…"
      />
      <div class="bar type-info">
        <button
          class="text"
          :aria-pressed="showPreview"
          @click="showPreview = !showPreview"
        >
          <Eye v-if="showPreview" /><EyeOff v-else />效果预览</button
        ><span class="grow" /><small>{{ count }} 字</small>
      </div>
    </div>
    <Transition name="unfold">
      <div v-if="showPreview" class="preview-fold">
        <div>
          <div class="preview" :class="{ muted: !draft }" dir="auto">
            <template v-if="draft" v-for="(token, i) in preview" :key="i"
              ><br v-if="token.text === '\\n'" /><u
                v-else-if="token.term"
                :title="token.text"
                >{{ token.term }}</u
              ><span v-else-if="token.tag" class="tag-text">{{
                token.text
              }}</span
              ><template v-else>{{ token.text }}</template></template
            >
            <template v-else>输入后可在此查看译文与术语。</template>
          </div>
        </div>
      </div>
    </Transition>
    <div class="diagnosis" role="status">
      <div
        class="bar ink-in"
        :key="dirty ? 'editing' : valid ? 'pass' : 'check'"
      >
        <template v-if="dirty"
          ><PencilLine /><span>尚未保存，保存后检查</span></template
        >
        <template v-else-if="valid"
          ><CheckCircle2 class="good" /><span>已通过结构检查</span></template
        >
        <template v-else-if="row.issues.length"
          ><CircleAlert class="changed" /><span
            >待复核 · {{ row.issues.length }} 项</span
          ></template
        >
        <template v-else><PencilLine /><span>等待翻译</span></template>
      </div>
      <ul v-if="row.issues.length">
        <li v-if="dirty" class="last-review">上次检查</li>
        <li v-for="issue in row.issues" :key="issue">{{ issue }}</li>
      </ul>
    </div>
    <div class="bar actions">
      <button :disabled="busy" class="text" @click="emit('translate')">
        <RefreshCcw />重译本条
      </button>
      <span class="grow" />
      <button
        class="primary"
        :disabled="busy || !draft.trim()"
        title="保存并检查 (Ctrl+S)"
        @click="emit('save', false)"
      >
        <Check />{{ saving ? "保存中…" : "保存并检查" }}
      </button>
      <button
        class="secondary advance"
        title="保存并前往下一条 (Ctrl+Enter)"
        aria-label="保存并前往下一条"
        :disabled="busy || !draft.trim()"
        @click="emit('save', true)"
      >
        <ArrowRight />
      </button>
    </div>
  </section>
</template>
