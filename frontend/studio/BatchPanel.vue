<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  X,
  Search,
  ArrowRight,
  Play,
  FolderOpen,
  Files,
  ScanLine,
  LoaderCircle,
} from "lucide-vue-next";
import type { Action, Status } from "../bridge";
import Overlay from "../Overlay.vue";
import VirtualList from "./VirtualList.vue";

const props = defineProps<{
  status: Status;
  busy: boolean;
  open: boolean;
  scanFirst: boolean;
}>();
const emit = defineEmits<{
  close: [];
  act: [action: Action, args?: Record<string, unknown>];
}>();
const route = computed(() => {
  const services = props.status.services;
  const primary = services?.accounts.find((p) => p.id === services.active);
  const rest = services?.fallback
    ? services.accounts.filter(
        (p) => p.id !== primary?.id && services.backups?.includes(p.id),
      )
    : [];
  if (primary && services?.parallel && rest.length) {
    const workers = [primary, ...rest];
    return {
      label:
        workers.length + " 路并行 · " + workers.map((p) => p.name).join(" + "),
      limit: Math.min(
        4096,
        workers.reduce((sum, p) => sum + p.concurrency, 0),
      ),
    };
  }
  return {
    label: primary?.model || props.status.config.model || "未配置模型",
    limit: primary?.concurrency || props.status.config.concurrency,
  };
});
const query = ref(""),
  selected = ref(new Set<string>()),
  scanning = ref(false);
const gaps = computed(() =>
  props.status.gaps?.active === props.status.active
    ? props.status.gaps
    : undefined,
);
const files = computed(() => {
  const q = query.value.toLowerCase().trim();
  const entries = gaps.value?.files ?? [];
  return q ? entries.filter((f) => f.name.toLowerCase().includes(q)) : entries;
});
const all = computed(
  () =>
    !!files.value.length &&
    files.value.every((f) => selected.value.has(f.name)),
);
function chooseAll() {
  const remove = all.value;
  for (const file of files.value) {
    if (remove) selected.value.delete(file.name);
    else selected.value.add(file.name);
  }
}
function scan() {
  if (!props.status.active || props.busy) return;
  selected.value.clear();
  query.value = "";
  scanning.value = true;
  emit("act", "scan");
}
function batch(args: Record<string, unknown>) {
  emit("close");
  emit("act", "batch", args);
}
watch(
  () => props.open,
  (value) => {
    if (value && props.scanFirst) scan();
  },
);
watch(
  () => props.busy,
  (v) => {
    if (!v) scanning.value = false;
  },
);
watch(
  () => props.status.active,
  () => {
    selected.value.clear();
    query.value = "";
  },
);
</script>
<template>
  <Overlay :open="open" label="批量任务" @close="emit('close')">
    <section class="batch-dialog">
      <div class="bar modal-head">
        <h2 class="grow">批量任务</h2>
        <button class="text" aria-label="关闭" @click="emit('close')">
          <X />
        </button>
      </div>
      <div class="bar batch-info">
        <b>批量翻译</b
        ><span class="grow trim" :title="route.label">{{ route.label }}</span
        ><small>并发上限 {{ route.limit }}</small>
      </div>
      <div class="batch-actions bar">
        <button
          v-if="status.resumable"
          class="secondary"
          :disabled="busy"
          @click="batch({ id: 'resume', online: true })"
        >
          <Play />继续任务
        </button>
        <button
          :disabled="busy"
          @click="batch({ id: 'directory', online: true })"
        >
          <FolderOpen />选择目录
        </button>
        <button
          :disabled="busy || !status.valid"
          @click="batch({ id: 'full', online: true })"
        >
          <Files />全量翻译
        </button>
      </div>
      <section class="gap-panel">
        <div class="bar">
          <div class="grow">
            <b>增量补译</b>
            <p v-if="!status.active">
              启用中文语言包后可扫描缺失和变更的原文。
            </p>
            <p v-else-if="!gaps">
              按 ID 比较当前汉化，首次扫描会建立原文快照。
            </p>
            <p v-else>
              {{ gaps.files.length }} 份文件 · {{ gaps.count }} 处待处理 ·
              {{ gaps.changed }} 处变更 · {{ gaps.skipped }} 份异常
            </p>
          </div>
          <button
            class="secondary"
            :disabled="busy || !status.active"
            @click="scan"
          >
            <LoaderCircle v-if="scanning" class="spin" /><ScanLine v-else />{{
              scanning ? "正在扫描" : "扫描缺失"
            }}
          </button>
        </div>
        <template v-if="gaps?.files.length">
          <div class="bar gap-search">
            <div class="field-with-icon grow">
              <Search /><input
                placeholder="搜索缺失文件"
                aria-label="搜索缺失文件"
                v-model="query"
              />
            </div>
            <button
              class="text"
              :disabled="!files.length || busy"
              @click="chooseAll"
            >
              {{ all ? "取消全选" : "全选" }}
            </button>
          </div>
          <VirtualList
            v-if="files.length"
            :count="files.length"
            :height="39"
            class="gap-files"
            v-slot="{ position }"
          >
            <label :key="files[position].name"
              ><input
                type="checkbox"
                :disabled="busy"
                v-model="selected"
                :value="files[position].name"
              />
              <span class="trim grow" :title="files[position].name">{{
                files[position].name
              }}</span
              ><small>{{ files[position].count }} 条</small>
            </label>
          </VirtualList>
          <p v-else>没有匹配的文件</p>
          <div class="bar gap-actions">
            <small class="grow"
              >{{ selected.size }} / {{ gaps.files.length }} 份已选</small
            >
            <button
              :disabled="busy || selected.size !== 1"
              @click="batch({ files: [...selected] })"
            >
              打开缺失条目
            </button>
            <button
              class="primary"
              :disabled="busy || !selected.size"
              @click="batch({ files: [...selected], online: true })"
            >
              批量翻译并导出<ArrowRight />
            </button>
          </div>
        </template>
      </section>
      <p>批量翻译会先复用已校验的译文，确认后才会联网。中断后可继续任务。</p>
    </section>
  </Overlay>
</template>
