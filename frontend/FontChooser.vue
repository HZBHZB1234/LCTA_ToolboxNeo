<script setup lang="ts">
import { ref, computed, watch, nextTick, onBeforeUnmount } from "vue";
import { ChevronDown, Search } from "lucide-vue-next";
import { fontFaces } from "./bridge";
import Modal from "./Modal.vue";
const props = defineProps<{ ids: string[]; busy: boolean; current?: string }>();
const emit = defineEmits<{ choose: [id: string]; modal: [open: boolean] }>();
const open = ref(false),
  query = ref(""),
  list = ref<HTMLElement>();
const filtered = computed(() =>
  props.ids.filter((id) =>
    id.toLowerCase().includes(query.value.toLowerCase()),
  ),
);
type Face = { font?: FontFace; name: string; chinese?: boolean };
const fonts = ref(new Map<string, Face>());
const requested = new Set<string>();
let alive = true,
  seq = 0,
  observer: IntersectionObserver | undefined;
async function load(ids: string[]) {
  for (let at = 0; at < ids.length; at += 24) {
    const batch = ids.slice(at, at + 24);
    try {
      const result = await fontFaces(batch);
      if (!alive) return;
      await Promise.all(
        result.map(async (info) => {
          const local = [info.postscript, info.full]
            .filter(Boolean)
            .map((n) => "local(" + JSON.stringify(n) + ")")
            .join(",");
          const name = "neo-preview-" + ++seq;
          if (!local) return;
          try {
            const font = await new FontFace(name, local).load();
            if (!alive) return;
            document.fonts.add(font);
            fonts.value.set(info.id, { font, name, chinese: info.chinese });
          } catch {
            fonts.value.set(info.id, { name: "" });
          }
        }),
      );
    } catch {
      /* A font may disappear while the picker is open. */
    }
    for (const id of batch)
      if (!fonts.value.has(id)) fonts.value.set(id, { name: "" });
  }
}
watch(open, (v) => {
  emit("modal", v);
  if (v) query.value = "";
});
watch([open, filtered], async () => {
  observer?.disconnect();
  if (!open.value) return;
  await nextTick();
  if (!list.value) return;
  list.value.scrollTop = 0;
  observer = new IntersectionObserver(
    (entries) => {
      const ids = entries
        .filter((e) => e.isIntersecting)
        .map((e) => (e.target as HTMLElement).dataset.id!)
        .filter((id) => !requested.has(id));
      ids.forEach((id) => requested.add(id));
      if (ids.length) load(ids);
    },
    { root: list.value, rootMargin: "100px" },
  );
  for (const el of list.value.querySelectorAll("[data-id]"))
    observer.observe(el);
});
onBeforeUnmount(() => {
  observer?.disconnect();
  alive = false;
  fonts.value.forEach(({ font }) => {
    if (font) document.fonts.delete(font);
  });
});
</script>
<template>
  <button
    class="font-combo"
    :disabled="busy"
    aria-label="选择系统字体"
    aria-haspopup="dialog"
    :aria-expanded="open"
    :title="current || '选择系统字体'"
    @click="open = true"
  >
    <span class="trim">{{ current || "选择系统字体" }}</span
    ><ChevronDown />
  </button>
  <Modal :open="open" title="选择系统字体" @close="open = false">
    <label class="bar"
      ><Search /><input autofocus placeholder="搜索字体" v-model="query"
    /></label>
    <div ref="list" class="font-list">
      <button
        v-for="id in filtered"
        :key="id"
        :data-id="id"
        :disabled="
          busy || fonts.get(id)?.chinese === false || fonts.get(id)?.name === ''
        "
        :title="id"
        :aria-label="id"
        @click="
          open = false;
          emit('choose', id);
        "
      >
        <span class="trim" :style="{ fontFamily: fonts.get(id)?.name }">
          {{
            fonts.get(id)?.name
              ? fonts.get(id)?.chinese
                ? "汉化预览 · Aa 123"
                : "The quick fox 0123"
              : fonts.has(id)
                ? "无法预览"
                : "…"
          }}
        </span>
        <small class="trim">{{ id }}</small>
        <small v-if="fonts.get(id)?.chinese === false">缺少中文字形</small>
      </button>
      <p v-if="!filtered.length">无匹配字体</p>
    </div>
  </Modal>
</template>
<style scoped>
.font-combo {
  max-width: min(58%, 22rem);
  min-width: 0;
  justify-content: space-between;
}
.font-list {
  max-height: 52vh;
  margin-top: 12px;
  overflow-y: auto;
  scrollbar-width: thin;
}
.font-list button {
  width: 100%;
  justify-content: space-between;
  border-width: 0 0 1px;
  border-radius: 0;
  padding: 14px 8px;
  min-height: 58px;
}
.font-list button span {
  font-size: 18px;
  min-width: 0;
  flex: 1;
  text-align: left;
}
.font-list small {
  max-width: 38%;
}
</style>
