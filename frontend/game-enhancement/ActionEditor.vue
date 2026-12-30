<script setup lang="ts">
import { computed, reactive, ref } from "vue";
import type { ActionItem, Action, Target, Targets } from "./bridge";
import { targetLabel } from "./options";

const props = defineProps<{
  item: ActionItem;
  targets: Targets;
  blocked: string;
}>();
const emit = defineEmits<{ execute: [action: Action] }>();
const values = reactive(
  Object.fromEntries(props.item.params.map((p) => [p.key, p.default])),
);
const choices = computed(() => {
  const { allies, enemies } = props.targets;
  const list: Target[] = [];
  if (props.item.target) {
    for (let ally = 0; ally < allies; ally++) list.push({ ally });
    if (props.item.target === "ally_or_team" && allies) list.push("team");
    if (props.item.target === "any") {
      for (let enemy = 0; enemy < enemies; enemy++) list.push({ enemy });
    }
  }
  return list;
});
// Follow the game selection until the user explicitly chooses a slot.
const picked = ref("");
const selected = computed(() => {
  const current = props.targets.selected;
  const label = picked.value || (current && targetLabel(current));
  return (
    choices.value.find((t) => targetLabel(t) === label) ??
    (picked.value ? undefined : choices.value[0])
  );
});
const issue = computed(() => {
  if (props.item.target && !selected.value)
    return choices.value.length
      ? "所选目标已离场，请重新选择。"
      : "暂无可选目标，请等待游戏回传单位信息。";
  for (const p of props.item.params) {
    const value = values[p.key];
    if (p.kind === "text" && !p.allow_empty && !String(value).trim())
      return "请输入" + p.title;
    if (
      p.kind === "number" &&
      (!Number.isInteger(value) ||
        Number(value) < p.min ||
        Number(value) > p.max)
    )
      return p.title + "需为 " + p.min + " 至 " + p.max + " 之间的整数";
  }
  return "";
});
function execute() {
  if (issue.value || props.blocked) return;
  const id = props.item.id;
  const target = selected.value;
  const value = Number(values.value);
  const name = String(values.name ?? "");
  switch (id) {
    case "M08":
    case "M19":
    case "M23":
    case "A07":
    case "A31":
      return emit("execute", { id });
    case "M13":
    case "M17":
    case "M20":
      return emit("execute", { id, value });
  }
  if (!target) return;
  if (id === "A21" && target !== "team") return emit("execute", { id, target });
  if (id === "A25" && target !== "team")
    return emit("execute", { id, target, name });
  if (target !== "team" && "enemy" in target) return;
  if (id === "M10") return emit("execute", { id, target, value });
  if (id === "A17") return emit("execute", { id, target });
  if (target === "team") return;
  if (id === "A18" || id === "A19")
    return emit("execute", { id, target, value });
  if (id === "A20") return emit("execute", { id, target });
  if (id === "A24")
    emit("execute", {
      id,
      target,
      name,
      stacks: Number(values.stacks),
      turns: Number(values.turns),
      rounds: Number(values.rounds),
    });
}
</script>
<template>
  <select
    v-if="item.target"
    :aria-label="item.title + '目标'"
    :disabled="!choices.length"
    :value="selected ? targetLabel(selected) : ''"
    @change="picked = ($event.target as HTMLSelectElement).value"
  >
    <option v-if="!selected" disabled value="">请选择目标</option>
    <option v-for="t in choices" :key="targetLabel(t)" :value="targetLabel(t)">
      {{ targetLabel(t) }}
    </option>
  </select>
  <label v-for="p in item.params" :key="p.key">
    {{ p.title }}
    <input
      v-if="p.kind === 'number'"
      v-model.number="values[p.key]"
      type="number"
      :min="p.min"
      :max="p.max"
      :step="p.step ?? 1"
    />
    <input
      v-else
      v-model="values[p.key]"
      type="text"
      :required="!p.allow_empty"
    />
  </label>
  <button
    :disabled="!!issue || !!blocked"
    :title="blocked || issue || item.title"
    @click="execute"
  >
    执行
  </button>
  <small v-if="issue" class="ge-explain">{{ issue }}</small>
</template>
