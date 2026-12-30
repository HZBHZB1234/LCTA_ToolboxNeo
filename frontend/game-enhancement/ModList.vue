<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Boxes,
  CircleAlert,
  Compass,
  Gauge,
  Search,
  SearchX,
  Skull,
  SlidersHorizontal,
  Swords,
  Users,
} from "lucide-vue-next";
import ActionEditor from "./ActionEditor.vue";
import FeatureRow from "./FeatureRow.vue";
import type {
  Action,
  ActionItem,
  FeatureId,
  Mod,
  Options,
  Page,
} from "./bridge";
import { enabled, type RowInfo } from "./options";

const props = defineProps<{
  page: Page;
  row: (id: FeatureId) => RowInfo;
  blocked: string;
}>();
const draft = defineModel<Options>({ required: true });
defineEmits<{ execute: [payload: { item: ActionItem; action: Action }] }>();
const search = ref(""),
  filter = ref("all"),
  selected = ref("");
const catalog = ref<HTMLElement>();
const groupIcons: Record<string, typeof Gauge> = {
  速度与控制: Gauge,
  战斗: Swords,
  单位操作: Users,
  敌方: Skull,
  资源: Boxes,
  探索: Compass,
};
function category(item: Mod) {
  return item.group === "时间" || item.group === "控制"
    ? "速度与控制"
    : item.group;
}
function hasError(item: Mod) {
  const info = props.row(item.id);
  return !!(info.receipt?.error || info.errors.length);
}
function match(item: Mod) {
  const query = search.value.trim().toLowerCase();
  if (
    query &&
    ![
      item.title,
      category(item),
      item.group,
      item.id,
      item.key,
      item.risk,
    ].some((v) => v.toLowerCase().includes(query))
  )
    return false;
  switch (filter.value) {
    case "on":
      return enabled(item, draft.value);
    case "changed": {
      const info = props.row(item.id);
      return !!(info.saved || info.active);
    }
    case "action":
      return item.kind === "action";
    case "error":
      return hasError(item);
    default:
      return true;
  }
}
const groups = computed(() => {
  const result = new Map<string, Mod[]>();
  for (const item of props.page.mods) {
    const name = category(item);
    if (!result.has(name)) result.set(name, []);
    result.get(name)!.push(item);
  }
  return [...result].map(([name, items]) => ({
    name,
    items,
    icon: groupIcons[name] ?? SlidersHorizontal,
    visible: new Set(items.filter(match).map((item) => item.id)),
    error: items.some(hasError),
  }));
});
const current = computed(
  () =>
    groups.value.find((g) => g.name === selected.value && g.visible.size) ??
    groups.value.find((g) => g.visible.size),
);
function resetFilter() {
  search.value = "";
  filter.value = "all";
}
function pickCategory(name: string) {
  selected.value = name;
  // Return the first item to view after switching from a long group.
  const list = catalog.value;
  const top = list?.closest("main")?.getBoundingClientRect().top ?? 0;
  if (list && list.getBoundingClientRect().top < top + 60)
    list.scrollIntoView({ block: "start" });
}
function reveal(id: FeatureId) {
  const item = props.page.mods.find((m) => m.id === id);
  if (!item) return;
  resetFilter();
  selected.value = category(item);
}
defineExpose({ reveal });
</script>

<template>
  <div class="ge-mods">
    <div class="bar ge-search">
      <label class="grow">
        <Search />
        <input
          v-model="search"
          type="search"
          aria-label="搜索修改项"
          placeholder="搜索修改项"
        />
      </label>
      <select v-model="filter" aria-label="筛选修改项">
        <option value="all">全部修改项</option>
        <option value="on">已开启</option>
        <option value="changed">有更改</option>
        <option value="action">一次性操作</option>
        <option value="error">有异常</option>
      </select>
    </div>
    <div class="ge-catalog" ref="catalog">
      <div class="ge-categories" role="group" aria-label="修改分类">
        <button
          v-for="group in groups"
          :key="group.name"
          :disabled="!group.visible.size"
          :aria-pressed="group.name === current?.name"
          @click="pickCategory(group.name)"
        >
          <component :is="group.icon" />{{ group.name }}
          <CircleAlert
            v-if="group.error && group.visible.size"
            class="ge-error"
            aria-label="有异常"
          />
          <small>{{ group.visible.size }}</small>
        </button>
      </div>
      <div class="ge-surface ge-results">
        <div v-if="!current" class="blank">
          <SearchX />没有匹配的修改项
          <button
            v-if="search || filter !== 'all'"
            class="text"
            @click="resetFilter"
          >
            清除筛选
          </button>
        </div>
        <section
          v-for="group in groups"
          :key="group.name"
          v-show="current?.name === group.name"
          :aria-label="group.name"
        >
          <FeatureRow
            v-for="item of group.items"
            :key="item.id"
            :hidden="!group.visible.has(item.id)"
            :id="item.id"
            :title="item.title"
            :info="row(item.id)"
            :class="{
              'ge-action':
                item.kind === 'action' && (item.target || item.params.length),
            }"
            :hint="
              item.id === 'A21' || item.id === 'A17' ? item.risk : undefined
            "
          >
            <input
              v-if="item.kind === 'switch'"
              v-model="draft.mods[item.id]"
              type="checkbox"
              class="switch"
              role="switch"
              :aria-label="item.title"
            />
            <template v-else-if="item.kind === 'number'">
              <label class="ge-number">
                <input
                  v-model.number="draft.mods[item.id].value"
                  type="number"
                  :aria-label="item.title + '数值'"
                  :min="item.min"
                  :max="item.max"
                  :step="item.step ?? 1"
                  :title="item.min + ' – ' + item.max"
                />
                {{ item.unit }}
              </label>
              <input
                v-model="draft.mods[item.id].enabled"
                type="checkbox"
                class="switch"
                role="switch"
                :aria-label="item.title"
              />
            </template>
            <select
              v-else-if="item.kind === 'select'"
              v-model="draft.mods[item.id]"
              :aria-label="item.title"
            >
              <option
                v-for="choice of item.choices"
                :key="choice.value"
                :value="choice.value"
                :disabled="!choice.supported"
              >
                {{ choice.title }}{{ choice.supported ? "" : "（暂不支持）" }}
              </option>
            </select>
            <ActionEditor
              v-else
              :item="item"
              :blocked="blocked"
              :targets="page.session.feedback.targets"
              @execute="$emit('execute', { item, action: $event })"
            />
            <template
              #extra
              v-if="item.kind === 'number' && item.presets?.length"
            >
              <div
                class="ge-presets"
                role="group"
                :aria-label="item.title + '预设'"
              >
                <button
                  v-for="n of item.presets"
                  :key="n"
                  :aria-pressed="draft.mods[item.id].value === n"
                  @click="draft.mods[item.id].value = n"
                >
                  {{
                    item.unit === "%" ? n / 100 + "×" : n + (item.unit ?? "")
                  }}
                </button>
              </div>
            </template>
          </FeatureRow>
        </section>
      </div>
    </div>
  </div>
</template>
