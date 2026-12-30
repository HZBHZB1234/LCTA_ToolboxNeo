<script setup lang="ts">
import { computed } from "vue";
import { Camera, Check, EyeOff, Monitor } from "lucide-vue-next";
import FeatureRow from "./FeatureRow.vue";
import type {
  DisplayItem,
  FeatureId,
  HiddenGroups,
  Options,
  Page,
} from "./bridge";
import { hiddenLabels, type RowInfo } from "./options";

const props = defineProps<{ page: Page; row: (id: FeatureId) => RowInfo }>();
const draft = defineModel<Options>({ required: true });
const display = computed(() => draft.value.display);
const hints = {
  E01: "用百分比显示拼点胜率",
  E08: "可能增加设备负载",
  M01: "可能错过剧情内容",
};
const general = computed(() =>
  props.page.enhancements.filter(
    (item): item is DisplayItem & { id: keyof typeof hints } =>
      Object.hasOwn(hints, item.id),
  ),
);
const zoom = computed(() => props.row("E04"));
const cameraModes = [
  ["default", "默认"],
  ["lock", "锁定"],
  ["zoom", "自定义缩放"],
] as const;
const camera = computed(() =>
  display.value.E03 ? "lock" : display.value.E04 !== null ? "zoom" : "default",
);
function changeCamera(mode: (typeof cameraModes)[number][0]) {
  display.value.E03 = mode === "lock";
  display.value.E04 = mode === "zoom" ? props.page.skillZoomOnPercent : null;
}
const hiddenCount = computed(
  () => Object.values(display.value.E07).filter(Boolean).length,
);
function showAll() {
  for (const key of Object.keys(hiddenLabels) as (keyof HiddenGroups)[])
    display.value.E07[key] = false;
}
</script>

<template>
  <div class="ge-display">
    <section class="ge-surface ge-camera">
      <h2><Camera />战斗镜头</h2>
      <FeatureRow id="E02" title="画面震动" :info="row('E02')">
        <label class="ge-number">
          <input
            v-model.number="display.E02"
            type="number"
            min="0"
            max="100"
            aria-label="画面震动"
          />%
        </label>
        <template #extra>
          <div class="ge-slider">
            <input
              type="range"
              min="0"
              max="100"
              aria-label="画面震动强度"
              v-model.number="display.E02"
            />
            <small>关闭</small><small>原始强度</small>
          </div>
        </template>
      </FeatureRow>
      <FeatureRow id="E03" title="技能镜头" :info="row('E03')">
        <template #extra>
          <div class="ge-modes" role="radiogroup" aria-label="技能镜头">
            <label v-for="[mode, title] in cameraModes" :key="mode">
              <input
                type="radio"
                name="ge-camera"
                :checked="camera === mode"
                @change="changeCamera(mode)"
              />
              {{ title }}
            </label>
          </div>
        </template>
      </FeatureRow>
      <FeatureRow
        v-if="
          display.E04 !== null ||
          zoom.active ||
          zoom.saved ||
          zoom.errors.length ||
          zoom.receipt?.error
        "
        id="E04"
        title="缩放比例"
        :info="zoom"
      >
        <label v-if="display.E04 !== null" class="ge-number">
          <input
            v-model.number="display.E04"
            type="number"
            min="0"
            max="150"
            aria-label="缩放比例"
          />%
        </label>
        <small v-else>已关闭</small>
      </FeatureRow>
    </section>

    <section class="ge-surface ge-general">
      <h2><Monitor />游戏体验</h2>
      <FeatureRow
        v-for="item in general"
        :key="item.id"
        :id="item.id"
        :title="item.title"
        :info="row(item.id)"
        :hint="hints[item.id]"
      >
        <input
          class="switch"
          type="checkbox"
          role="switch"
          :aria-label="item.title"
          v-model="display[item.id]"
        />
      </FeatureRow>
    </section>
    <section class="ge-surface ge-visibility">
      <FeatureRow id="E07" title="隐藏界面元素" :info="row('E07')">
        <button v-if="hiddenCount" class="text" @click="showAll">
          全部显示
        </button>
        <template #extra>
          <EyeOff class="ge-eye" />
          <div class="ge-choices">
            <label v-for="(title, group) of hiddenLabels" :key="group">
              <input type="checkbox" v-model="display.E07[group]" />
              <span><Check v-if="display.E07[group]" /></span>
              {{ title }}
            </label>
          </div>
        </template>
      </FeatureRow>
    </section>
  </div>
</template>
