<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from "vue";
import { Check } from "lucide-vue-next";
import Modal from "../Modal.vue";
import type { Controller } from "./useGameEnhancement";
import {
  exercises,
  initial,
  valid,
  replay,
  report,
  emptyPractice,
  type Rule,
  type Choice,
} from "./practice";

const props = defineProps<{ control: Controller }>();
const emit = defineEmits<{ modal: [open: boolean] }>();
const c = props.control;
const groups = [...new Set(exercises.map((item) => item.group))];
const group = ref(groups[0]);
const run = computed(() => c.session?.practice);
const settings = computed(() => run.value?.settings ?? {});
const active = computed(() => Object.keys(settings.value));
const enabled = computed(
  () => !!run.value && c.editable && !c.real && !!c.session?.options.selfCheck,
);
const rows = computed(() =>
  exercises.filter((item) => item.group === group.value),
);
const scenario = computed(() =>
  replay(run.value ?? emptyPractice(), c.session?.options.pace),
);
const baseline = replay(emptyPractice());
const results = computed(() => {
  const base = report(group.value, baseline);
  return report(group.value, scenario.value).map(([title, value], i) => ({
    title,
    value,
    before: base[i][1],
  }));
});
const selected = ref<Rule>();
const draft = ref<Choice>({ mode: 0, value: 0 });
function usesValue(item: Rule, mode: number) {
  return !!item.label && (item.id !== "A27" || mode < 2);
}
const submitted = computed(() => ({
  mode: draft.value.mode,
  value:
    selected.value && usesValue(selected.value, draft.value.mode)
      ? draft.value.value
      : 0,
}));
function open(rule: Rule) {
  if (!enabled.value) return;
  draft.value = { ...(settings.value[rule.id] ?? initial(rule)) };
  selected.value = rule;
}
function commit(item: Rule, choice: Choice | null) {
  if (!enabled.value || !c.session || (choice && !valid(item, choice))) return;
  selected.value = undefined;
  void c.request("apply", c.session.options, !!choice, { id: item.id, choice });
}
function toggle(item: Rule, e: Event) {
  const on = !!settings.value[item.id];
  (e.target as HTMLInputElement).checked = on;
  if (on) commit(item, null);
  else open(item);
}
watch(selected, (value) => emit("modal", !!value));
watch(
  () => [c.session?.sessionId, c.session?.revision, enabled.value] as const,
  ([id, revision, ready], [old, prior]) => {
    if (!ready || id !== old || revision !== prior) selected.value = undefined;
  },
);
onBeforeUnmount(() => {
  if (selected.value) emit("modal", false);
});
</script>
<template>
  <section class="card practice" aria-label="离线行为演练">
    <div class="flow-row">
      <h2 class="grow">离线行为演练</h2>
      <small>{{ active.length }} 项开启 · 仅限样例</small>
    </div>
    <p>
      每次调整都从初始样例重新计算。单次动作只执行一次，不写入游戏、存档或账号。
    </p>
    <div class="groups" role="group" aria-label="演练分类">
      <button
        v-for="g in groups"
        :key="g"
        :aria-pressed="g === group"
        @click="group = g"
      >
        {{ g
        }}<span
          v-if="exercises.some((i) => i.group === g && settings[i.id])"
          aria-hidden="true"
        >
          •</span
        >
      </button>
    </div>
    <div class="grid">
      <div>
        <div
          v-for="item in rows"
          :key="item.id"
          class="exercise"
          :data-case="item.id"
        >
          <div class="grow">
            <b>{{ item.title }}</b>
            <small
              >{{ item.id }}{{ item.alias ? " / " + item.alias : "" }}</small
            >
            <p><span class="caution">风险</span> {{ item.risk }}</p>
            <button
              class="text edit"
              v-if="settings[item.id] && (item.label || item.modes)"
              :disabled="!enabled"
              @click="open(item)"
            >
              {{ item.modes?.[settings[item.id].mode] }}
              {{
                usesValue(item, settings[item.id].mode)
                  ? item.label + " " + settings[item.id].value
                  : ""
              }}
              · 调整
            </button>
          </div>
          <input
            type="checkbox"
            class="switch"
            :aria-label="item.title"
            :disabled="!enabled"
            :checked="!!settings[item.id]"
            @change="toggle(item, $event)"
          />
        </div>
      </div>
      <div class="result">
        <div class="flow-row">
          <b class="grow">{{ group }}样例</b><small>初始 → 当前</small>
        </div>
        <dl aria-label="样例对照">
          <div v-for="(line, index) in results" :key="index">
            <dt>{{ line.title }}</dt>
            <dd :class="{ changed: line.value !== line.before }">
              <span v-if="line.value !== line.before">{{ line.before }} → </span
              >{{ line.value }}
            </dd>
          </div>
        </dl>
        <p v-if="group === '流程'">
          普通剧情和一轮指挥，候选胜率为
          42%、83%、57%。手动提交优先，其次是胜率选择，最后是延迟提交。
        </p>
        <p v-if="group === '判定'">
          样例默认反面。可切换硬币朝向观察正面威力。预测增量仅用于对照。
        </p>
        <p v-if="group === '敌方'">
          起始生命为 120 和 90，各承受两次 10 点伤害。指定剩余值优先于持续必杀。
        </p>
        <p v-if="group === '单位'">
          先设值再回满，最后演练消耗 8 点理智。各分类使用独立样例。
        </p>
        <p v-if="group === '探索'">
          每秒基础距离为 4，叠加模拟时间倍率和探索移速。
        </p>
        <p v-if="scenario.errors.length" role="alert">
          已忽略无效项 {{ scenario.errors.join("、") }}
        </p>
      </div>
    </div>
    <p class="limit">
      M25 / B13 · 皮肤解锁仅在实机修改区提供（类型缺失时明确报错），演练不含该项，也不更改权益或安装组件。
    </p>
  </section>
  <Modal
    :open="!!selected"
    :title="selected?.title ?? '确认演练'"
    @close="selected = undefined"
  >
    <template v-if="selected">
      <p><span class="caution">风险</span> {{ selected.risk }}</p>
      <p>只在当前离线演练中使用。关闭后按剩余选项重新计算。</p>
      <label v-if="selected.modes" class="field"
        >选项
        <select v-model.number="draft.mode" aria-label="演练选项">
          <option v-for="(name, i) in selected.modes" :key="i" :value="i">
            {{ name }}
          </option>
        </select>
      </label>
      <label v-if="usesValue(selected, draft.mode)" class="field">
        {{ selected.label }}
        <input
          type="number"
          :min="selected.min"
          :max="selected.max"
          step="1"
          v-model.number="draft.value"
        />
      </label>
      <p v-if="!valid(selected, submitted)" role="alert">
        请输入 {{ selected.min }} 至 {{ selected.max }} 的整数。
      </p>
      <div class="flow-row footer">
        <button class="text" @click="c.stop()">紧急关闭</button
        ><span class="grow"></span>
        <button autofocus @click="selected = undefined">取消</button>
        <button
          class="primary"
          :disabled="!enabled || !valid(selected, submitted)"
          @click="commit(selected, submitted)"
        >
          <Check />确认演练
        </button>
      </div>
    </template>
  </Modal>
</template>
<style scoped>
.practice {
  display: grid;
  gap: 12px;
  min-width: 0;
}
.groups {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}
.groups button,
.edit {
  font-size: 13px;
  padding: 5px 10px;
}
.groups button[aria-pressed="true"] {
  color: var(--accent);
  background: color-mix(in srgb, var(--accent) 12%, var(--card));
  border-color: var(--accent);
}
.grid {
  display: grid;
  grid-template-columns: minmax(0, 1.3fr) minmax(205px, 1fr);
  gap: 16px;
  align-items: start;
}
.exercise {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 0;
  border-top: 1px solid var(--line);
}
.exercise small {
  margin-left: 6px;
}
.exercise p,
.result p {
  font-size: 12px;
  margin-top: 5px;
  line-height: 1.55;
}
.caution {
  color: var(--warning, #d57c55);
}
.edit {
  padding-left: 0;
  color: var(--accent);
}
.result {
  padding: 14px;
  background: var(--bg);
  border-radius: 10px;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.result dl {
  margin: 8px 0 0;
}
.result dl div,
.field {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 8px 0;
}
dd {
  margin: 0;
  font-variant-numeric: tabular-nums;
}
dt,
dd span,
.limit {
  color: var(--muted);
}
.changed {
  color: var(--accent);
  font-weight: 600;
}
.limit {
  font-size: 12px;
}
.field {
  margin-top: 10px;
}
.field input,
.field select {
  width: 55%;
}
.footer {
  margin-top: 20px;
}
@container (max-width:590px) {
  .grid {
    grid-template-columns: minmax(0, 1fr);
  }
  .result {
    grid-row: 1;
  }
}
</style>
