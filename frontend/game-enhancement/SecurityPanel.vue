<script setup lang="ts">
import { TriangleAlert, Trash2 } from "lucide-vue-next";
import FeatureRow from "./FeatureRow.vue";
import type { FeatureId, Mode, Options, Page } from "./bridge";
import {
  modeLabels,
  recordLabels,
  recordWarning,
  safetyHint,
  type RowInfo,
} from "./options";

const props = defineProps<{
  busy: boolean;
  page: Page;
  row: (id: FeatureId) => RowInfo;
}>();
defineEmits<{ clear: [] }>();
const draft = defineModel<Options>({ required: true });

function changeMode(event: Event) {
  const mode = (event.target as HTMLSelectElement).value as Mode["mode"];
  const saved = props.page.saved.security.X01;
  draft.value.security.X01 =
    mode === "manual"
      ? saved.mode === "manual"
        ? structuredClone(saved)
        : { mode, counts: [0, 0, 0, 0], window_ms: 0, jitter_ms: 0 }
      : { mode };
}
</script>
<template>
  <div class="ge-security">
    <div class="ge-alert">
      <TriangleAlert />
      <span>{{ recordWarning }}这些设置不能保证账号安全。</span>
    </div>
    <section class="ge-surface">
      <div class="bar ge-section-top">
        <h2 class="grow">修改游戏记录</h2>
        <button class="text" :disabled="busy" @click="$emit('clear')">
          <Trash2 />清除安全设置
        </button>
      </div>
      <div v-if="page.security.domains.length" class="ge-domains">
        <FeatureRow
          v-for="item of page.security.domains"
          :key="item.id"
          :id="item.id"
          :title="recordLabels[item.id]"
          :info="row(item.id)"
        >
          <input
            class="switch"
            type="checkbox"
            role="switch"
            :aria-label="recordLabels[item.id]"
            v-model="draft.security[item.id]"
          />
        </FeatureRow>
      </div>
      <p v-else class="ge-unavailable">暂无可用的记录设置</p>
    </section>
    <section class="ge-surface">
      <FeatureRow
        id="X01"
        title="计数模式"
        :hint="safetyHint"
        :info="row('X01')"
      >
        <select
          aria-label="计数模式"
          :value="draft.security.X01.mode"
          @change="changeMode"
        >
          <option v-for="(name, key) of modeLabels" :key="key" :value="key">
            {{ name }}
          </option>
        </select>
        <template #extra>
          <div v-if="draft.security.X01.mode === 'manual'" class="ge-manual">
            <label v-for="(_, index) of draft.security.X01.counts" :key="index">
              计数 {{ index + 1 }}
              <input
                type="number"
                min="0"
                max="4294967295"
                v-model.number="draft.security.X01.counts[index]"
              />
            </label>
            <label
              >窗口（毫秒）
              <input
                type="number"
                min="0"
                max="4294967295"
                v-model.number="draft.security.X01.window_ms"
              />
            </label>
            <label
              >抖动（毫秒）
              <input
                type="number"
                min="0"
                max="4294967295"
                v-model.number="draft.security.X01.jitter_ms"
              />
            </label>
          </div>
        </template>
      </FeatureRow>
    </section>
  </div>
</template>
