<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { Search } from "lucide-vue-next";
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
  filter = ref("all");
const collapsed = ref(new Set<string>());
watch([search, filter], () => collapsed.value.clear());
function match(item: Mod) {
  const query = search.value.trim().toLowerCase();
  if (
    ![item.title, item.group, item.id, item.key, item.risk].some((v) =>
      v.toLowerCase().includes(query),
    )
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
    case "error": {
      const info = props.row(item.id);
      return !!(info.receipt?.error || info.errors.length);
    }
    default:
      return true;
  }
}
const groups = computed(() => {
  const result = new Map<string, Mod[]>();
  for (const item of props.page.mods) {
    if (!result.has(item.group)) result.set(item.group, []);
    result.get(item.group)!.push(item);
  }
  return [...result].map(([name, items]) => ({
    name,
    items,
    visible: new Set(items.filter(match).map((item) => item.id)),
  }));
});
const total = computed(() =>
  groups.value.reduce((sum, g) => sum + g.visible.size, 0),
);
</script>
<template>
  <section id="ge-mods" aria-labelledby="ge-mods-title">
    <h2 id="ge-mods-title">
      修改 <small>{{ total }} / {{ page.mods.length }} 项</small>
    </h2>
    <div class="bar ge-search">
      <Search />
      <input
        class="grow"
        v-model="search"
        type="search"
        aria-label="搜索修改项"
        placeholder="搜索名称、编号、分组或风险"
      />
      <select v-model="filter" aria-label="筛选修改项">
        <option value="all">全部修改项</option>
        <option value="on">草稿已启用</option>
        <option value="changed">有差异</option>
        <option value="action">一次性动作</option>
        <option value="error">有错误</option>
      </select>
    </div>
    <p v-if="!total">没有匹配的修改项。</p>
    <p v-else>
      {{ blocked || "执行一次性动作会单独确认，不会应用其他草稿。" }}
    </p>
    <details
      v-for="group in groups"
      :key="group.name"
      v-show="group.visible.size"
      :open="!collapsed.has(group.name)"
      @toggle="
        ($event.target as HTMLDetailsElement).open
          ? collapsed.delete(group.name)
          : collapsed.add(group.name)
      "
    >
      <summary>
        {{ group.name }} <small>{{ group.visible.size }} 项</small>
      </summary>
      <FeatureRow
        v-for="item of group.items"
        :key="item.id"
        v-show="group.visible.has(item.id)"
        :id="item.id"
        :title="item.title"
        :hint="item.risk"
        :info="row(item.id)"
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
          <select
            v-if="item.presets?.length"
            :aria-label="item.title + '预设'"
            value=""
            @change="
              draft.mods[item.id].value = Number(
                ($event.target as HTMLSelectElement).value,
              );
              ($event.target as HTMLSelectElement).value = '';
            "
          >
            <option disabled value="">预设</option>
            <option v-for="n of item.presets" :key="n" :value="n">
              {{ n }}{{ item.unit }}
            </option>
          </select>
          <label>
            <input
              v-model.number="draft.mods[item.id].value"
              type="number"
              :aria-label="item.title + '数值'"
              :min="item.min"
              :max="item.max"
              :step="item.step ?? 1"
              :title="`${item.min} – ${item.max}，初值 ${item.initial ?? item.default}`"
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
      </FeatureRow>
    </details>
  </section>
</template>
