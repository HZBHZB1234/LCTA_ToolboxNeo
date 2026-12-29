<script setup lang="ts">
import { computed } from "vue";
import {
  ArrowRight,
  Package,
  ScanLine,
  CheckCircle2,
  FolderOpen,
  Play,
  ListFilter,
  Languages,
  LoaderCircle,
} from "lucide-vue-next";
import { current, type Action, type Status, type Project } from "../bridge";
const props = defineProps<{
  status: Status;
  project?: Project;
  busy: boolean;
  compact?: boolean;
  scanning?: boolean;
}>();
const emit = defineEmits<{
  act: [action: Action, args?: Record<string, unknown>];
  packages: [];
  game: [];
  batch: [];
}>();
const ready = computed(() => props.status.valid && !!props.status.active);
const report = computed(() =>
  ready.value && props.status.gaps?.active === props.status.active
    ? props.status.gaps
    : undefined,
);
const generated = computed(() => !!props.status.generated);
const output = computed(() => generated.value || props.status.canApply);
const result = computed(() => props.project?.batchResult);
function translate() {
  if (!report.value?.files.length || props.busy) return;
  emit("act", "batch", {
    online: true,
    files: report.value.files.map((f) => f.name),
  });
}
const summary = computed(() => {
  const gaps = report.value;
  if (props.scanning) return "正在比对原文与当前汉化…";
  if (!props.status.valid) return "尚未配置游戏目录";
  if (!props.status.active) return "尚未启用汉化包";
  if (generated.value) return "完整汉化包已就绪";
  if (props.status.canApply) return "已有通过校验的译文";
  if (!gaps) return "检查缺失和变更条目";
  return gaps.count
    ? "发现 " + gaps.count.toLocaleString() + " 处待补译"
    : gaps.skipped
      ? "扫描结束，部分文件异常"
      : "未发现待补译内容";
});
const explanation = computed(() => {
  const gaps = report.value;
  if (!props.status.valid)
    return "设置游戏目录后即可检查汉化进度。翻译本地原文无需配置游戏。";
  if (!props.status.active) return "选择要对照的汉化包，扫描缺失和变更的原文。";
  if (output.value)
    return (
      (gaps?.count
        ? "上次扫描发现 " + gaps.count.toLocaleString() + " 处待补译。"
        : "") + "启用补译包前，仍使用当前汉化。"
    );
  if (!gaps) return "以韩文原文为准，参考日文和英文。扫描仅在本机进行。";
  return (
    "缺失 " +
    (gaps.count - gaps.changed).toLocaleString() +
    " · 变更 " +
    gaps.changed.toLocaleString() +
    " · 跳过 " +
    gaps.skipped +
    " 份异常文件"
  );
});
</script>
<template>
  <section class="incremental" :class="{ compact }" aria-label="增量补译">
    <div v-if="!compact && ready" class="pack-summary bar">
      <Package /><span>当前汉化</span
      ><b class="grow trim" :title="current(status)">{{ current(status) }}</b>
      <button class="text" :disabled="busy" @click="emit('packages')">
        切换<ArrowRight />
      </button>
    </div>
    <div class="gap-overview">
      <div class="gap-copy">
        <span v-if="!compact" class="gap-mark"
          ><LoaderCircle v-if="scanning" class="spin" /><CheckCircle2
            v-else-if="output || (report && !report.count)" /><ScanLine v-else
        /></span>
        <div class="grow">
          <strong class="trim" :key="summary">{{ summary }}</strong>
          <p v-if="!compact">{{ explanation }}</p>
          <small v-if="result"
            >已通过 {{ result.finished }} 份 ·
            {{ result.issues }} 份需复核</small
          >
        </div>
      </div>
      <div class="gap-controls">
        <button
          v-if="!status.valid"
          class="secondary"
          :disabled="busy"
          @click="emit('game')"
        >
          设置游戏目录<ArrowRight />
        </button>
        <button
          v-else-if="!status.active"
          class="secondary"
          :disabled="busy"
          @click="emit('packages')"
        >
          前往汉化管理<ArrowRight />
        </button>
        <template v-else>
          <button
            v-if="status.resumable"
            :disabled="busy"
            @click="emit('act', 'batch', { id: 'resume', online: true })"
          >
            <Play />继续任务
          </button>
          <button
            :class="report?.count || output ? 'text' : 'primary'"
            :disabled="busy"
            @click="emit('act', 'scan')"
          >
            <ScanLine />{{
              scanning ? "正在扫描" : report ? "重新扫描" : "扫描差异"
            }}
          </button>
          <button v-if="report?.count" :disabled="busy" @click="emit('batch')">
            <ListFilter />选择范围 · {{ report.files.length }} 份
          </button>
          <template v-if="generated">
            <button
              :disabled="busy"
              @click="emit('act', 'folder', { id: 'generated' })"
            >
              <FolderOpen />查看结果
            </button>
            <button
              :disabled="busy"
              class="primary"
              @click="emit('act', 'install', { id: '@generated' })"
            >
              <CheckCircle2 />启用补译包
            </button>
          </template>
          <button
            v-else-if="status.canApply"
            :disabled="busy"
            class="primary"
            @click="emit('act', 'generate')"
          >
            <Package />合并并生成完整包
          </button>
          <button
            v-else-if="report?.count"
            :disabled="busy || !report.files.length"
            class="primary"
            @click="translate"
          >
            <Languages />补译并生成汉化包
          </button>
        </template>
      </div>
    </div>
  </section>
</template>
<style scoped>
.incremental {
  border-block: 1px solid var(--line);
}
.pack-summary {
  padding: 12px 2px;
  font-size: 13px;
  color: var(--muted);
}
.pack-summary svg {
  color: var(--accent);
}
.pack-summary b {
  color: var(--fg);
  font-size: 14px;
}
.pack-summary button.text {
  padding-inline: 6px;
}
.gap-overview {
  display: flex;
  align-items: center;
  gap: 16px;
  padding: 22px;
  background: var(--side);
  margin: 0 0 18px;
  border-radius: 6px;
  flex-wrap: wrap;
}
.gap-copy {
  display: flex;
  align-items: center;
  min-width: 0;
  gap: 15px;
  flex: 1 1 258px;
}
.gap-mark {
  display: grid;
  place-items: center;
  width: 42px;
  height: 42px;
  flex: none;
  background: var(--selected);
  color: var(--accent);
  border-radius: 5px;
}
.gap-mark svg.lucide {
  width: 24px;
  height: 24px;
}
.gap-copy strong {
  display: block;
  font-size: 17px;
  animation: ink 0.19s var(--ease);
}
.gap-copy p {
  font-size: 13px;
  margin-top: 4px;
  color: var(--muted);
  line-height: 1.65;
}
.gap-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: flex-end;
  gap: 7px;
  margin-left: auto;
}
.compact {
  border: 0;
  flex: none;
}
.compact .gap-overview {
  background: none;
  margin: 0;
  padding: 0 0 10px;
  gap: 6px;
}
.compact .gap-copy {
  flex-basis: 160px;
}
.compact .gap-copy strong {
  font-size: 13px;
}
.compact .gap-controls button {
  font-size: 12px;
  min-height: 29px;
  padding: 4px 8px;
}
@media (max-width: 960px) {
  .gap-overview {
    padding: 16px;
    gap: 12px;
  }
  .gap-mark {
    width: 35px;
    height: 35px;
  }
  .gap-controls button {
    font-size: 12px;
    padding-inline: 9px;
  }
}
@media (max-width: 560px) {
  .gap-overview {
    padding: 14px;
  }
  .gap-mark {
    display: none;
  }
  .gap-controls {
    justify-content: flex-start;
    margin-left: 0;
  }
}
</style>
