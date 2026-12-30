<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from "vue";
import { Check, Play, RotateCcw, TriangleAlert } from "lucide-vue-next";
import Modal from "../Modal.vue";
import type { Controller } from "./useGameEnhancement";
import {
  actions,
  actionGroups,
  buildAction,
  changes,
  defaultMods,
  fieldGroups,
  fields,
  initialActionForm,
  isActive,
  modTitle,
  normalizeMods,
  sameMods,
  validMods,
  type ActionDef,
  type ActionForm,
  type Field,
  type ModAction,
  type Mods,
} from "./mods";

const props = defineProps<{ control: Controller; locked?: boolean }>();
const emit = defineEmits<{ modal: [open: boolean] }>();
const c = props.control;
const tabs = [...new Set([...fieldGroups, ...actionGroups, "回执"])];
const tab = ref(tabs[0]);
const applied = computed(() => normalizeMods(c.session?.options.mods));
const draft = ref<Mods>(normalizeMods(c.session?.options.mods));
const lastTime = ref(200);
const error = ref("");
const confirming = ref(false);
const selectedAction = ref<ActionDef>();
const actionForm = ref<ActionForm>({ kind: "", target: 0, targetId: "", value: 0, turn: 1, name: "" });
const sent = ref<{ actionId: number; defId: string; title: string }>();
const lastResult = ref<string>("");
const ready = computed(
  () => c.real && c.editable && !!c.session && !props.locked,
);
const groupFields = computed(() => fields.filter((f) => f.group === tab.value));
const groupActions = computed(() => actions.filter((a) => a.group === tab.value));
const dirty = computed(() => {
  const a = applied.value;
  const d = draft.value;
  const keys = Object.keys(defaultMods()).filter((k) => k !== "action") as (keyof Mods)[];
  return keys.some((k) => JSON.stringify(d[k]) !== JSON.stringify(a[k]));
});

function resetDraft() {
  const next = normalizeMods(c.session?.options.mods);
  draft.value = { ...next, action: null };
  if (next.timeScale > 0) lastTime.value = next.timeScale;
}
// Polling replaces session.value with an equal snapshot; watch primitives so
// the draft is only reset on a real session / revision change.
watch(
  () => `${c.session?.sessionId}:${c.session?.revision}`,
  () => resetDraft(),
  { immediate: true },
);
watch(
  () => c.session?.options.mods?.timeScale,
  (v) => {
    if (v && v > 0) lastTime.value = v;
  },
);
function setOptional(f: Field, on: boolean) {
  (draft.value as Record<string, unknown>)[f.key] = on ? (f.initial ?? f.min ?? 0) : null;
}
function toggleSwitch(f: Field, event: Event) {
  const next = !(draft.value as Record<string, unknown>)[f.key];
  if (!ready.value) {
    (event.target as HTMLInputElement).checked = !next;
    return;
  }
  (draft.value as Record<string, unknown>)[f.key] = next;
  (event.target as HTMLInputElement).checked = next;
}
function toggleOptional(f: Field, event: Event) {
  const on = (draft.value as Record<string, unknown>)[f.key] !== null;
  if (!ready.value) {
    (event.target as HTMLInputElement).checked = on;
    return;
  }
  setOptional(f, !on);
  (event.target as HTMLInputElement).checked = !on;
}
function toggleTime(event: Event) {
  const on = draft.value.timeScale !== 0;
  if (!ready.value) {
    (event.target as HTMLInputElement).checked = on;
    return;
  }
  draft.value.timeScale = on ? 0 : lastTime.value;
  (event.target as HTMLInputElement).checked = !on;
  if (!on) error.value = "";
}
function setTimeX(value: number) {
  const n = Math.round(value * 100);
  if (!Number.isFinite(n) || n < 50 || n > 1000) return;
  draft.value.timeScale = n;
  lastTime.value = n;
}
function apply(confirmed = false) {
  if (!ready.value || !c.session) return;
  if (!validMods(draft.value)) {
    error.value = "参数超出允许范围";
    return;
  }
  error.value = "";
  confirming.value = false;
  const options = {
    ...c.session.options,
    mods: { ...draft.value, action: null },
  };
  void c.request("apply", options, confirmed || isActive(draft.value));
}
function requestApply() {
  if (!ready.value || !dirty.value) return;
  if (!validMods(draft.value)) {
    error.value = "参数超出允许范围";
    return;
  }
  confirming.value = true;
}
function restoreDefaults() {
  if (!ready.value || !c.session) return;
  draft.value = defaultMods();
  error.value = "";
  void c.request("apply", { ...c.session.options, mods: defaultMods() }, false);
}
function openAction(def: ActionDef) {
  if (!ready.value) return;
  selectedAction.value = def;
  actionForm.value = initialActionForm(def);
}
const actionBuild = computed<{ ok: boolean; error: string; action?: ModAction }>(
  () => {
    const def = selectedAction.value;
    if (!def) return { ok: false, error: "" };
    const built = buildAction(def, actionForm.value, 1);
    return typeof built === "string"
      ? { ok: false, error: built }
      : { ok: true, error: "", action: built };
  },
);
function runAction() {
  const def = selectedAction.value;
  const built = actionBuild.value;
  if (!def || !ready.value || !c.session || !built.ok || !built.action) return;
  const seq = Date.now() % 2_000_000_000 || 1;
  const action = { ...built.action, id: seq };
  if (!validMods({ ...draft.value, action })) {
    error.value = "动作参数无效";
    return;
  }
  sent.value = { actionId: seq, defId: def.id, title: modTitle(def.id) };
  selectedAction.value = undefined;
  error.value = "";
  void c.request("apply", { ...c.session.options, mods: { ...draft.value, action } }, true);
}
// After the action snapshot arrives, capture its receipt and clear the
// one-shot action again (another Apply with the same options and action:null).
watch(
  [
    () => c.pending,
    () => c.session?.sessionId,
    () => c.session?.revision,
    () => c.session?.options.mods?.action?.id,
    () => c.editable,
  ],
  ([pending, id, revision, actionId, editable]) => {
    const s = sent.value;
    if (!s || pending || !editable || !c.session || c.session.sessionId !== id) return;
    if (actionId !== s.actionId) {
      // Rejected request never reached the session: drop the pending marker once
      // the host is idle again and the error text is visible.
      if (!pending && c.session.options.mods?.action?.id !== s.actionId) {
        sent.value = undefined;
      }
      return;
    }
    const row = c.session.feedback?.receipts?.[s.defId];
    const status = row
      ? row.error
        ? `失败 · ${row.error}`
        : `命中 ${row.hits}${row.value !== undefined ? ` · 值 ${row.value}` : ""}`
      : (c.session.feedback?.mods?.note ?? "已提交");
    lastResult.value = `${s.title}：${status}`;
    sent.value = undefined;
    void c.request(
      "apply",
      { ...c.session.options, mods: { ...normalizeMods(c.session.options.mods), action: null } },
      true,
    );
    void revision;
  },
);
watch(
  () => [confirming.value, !!selectedAction.value] as const,
  ([a, b]) => emit("modal", a || b),
);
watch(
  () => c.editable,
  (ok) => {
    if (!ok) {
      confirming.value = false;
      selectedAction.value = undefined;
    }
  },
);
onBeforeUnmount(() => emit("modal", false));

const modsStatus = computed(() => c.session?.feedback?.mods);
const receipts = computed(() =>
  Object.entries(c.session?.feedback?.receipts ?? {}).sort(([a], [b]) =>
    a.localeCompare(b),
  ),
);
function readbackText() {
  const m = modsStatus.value;
  if (!m) return "暂无回读";
  const time = m.timeScale ? `${(m.timeScale / 100).toFixed(2)}×` : "未读取";
  return `时间倍率 ${time} · 选中单位 #${m.selectedUnit || "—"} · 我方 ${m.allies} / 敌方 ${m.enemies}${m.note ? ` · ${m.note}` : ""}`;
}
</script>
<template>
  <section class="card mods" aria-label="实机功能修改">
    <div class="flow-row">
      <h2 class="grow">修改<small>真实会话 · 默认全部关闭</small></h2>
      <small v-if="!c.live">会话未就绪</small>
      <small v-else-if="!ready">等待会话可编辑</small>
      <small v-else>{{ isActive(draft) ? "有未应用的修改" : "未开启" }}</small>
    </div>
    <p class="notice">
      <TriangleAlert /> 修改会写入运行中的游戏状态，可能影响战斗、资源、进度与上报。每项独立开关，可随时“恢复默认”或使用顶部急停；关闭时按恢复记录还原。
    </p>
    <div class="tabs" role="tablist" aria-label="修改分类">
      <button
        v-for="g in tabs"
        :key="g"
        role="tab"
        :aria-pressed="tab === g"
        @click="tab = g"
      >
        {{ g }}
      </button>
    </div>
    <template v-if="groupFields.length">
      <div class="grid">
        <div v-for="f in groupFields" :key="f.key" class="field" :data-mod="f.id">
          <div class="grow">
            <b>{{ f.title }}</b>
            <small>{{ f.id }}{{ f.alias ? " / " + f.alias : "" }} · {{ f.risk }}</small>
          </div>
          <template v-if="f.kind === 'switch'">
            <input
              class="switch"
              type="checkbox"
              :aria-label="f.title"
              :checked="!!(draft as Record<string, unknown>)[f.key]"
              :disabled="!ready"
              @change="toggleSwitch(f, $event)"
            />
          </template>
          <template v-else-if="f.kind === 'time'">
            <div class="time">
              <input
                class="switch"
                type="checkbox"
                :aria-label="f.title"
                :checked="draft.timeScale !== 0"
                :disabled="!ready"
                @change="toggleTime"
              />
              <input
                type="number"
                :aria-label="f.title + '倍率'"
                min="0.5"
                max="10"
                step="0.05"
                :value="draft.timeScale ? draft.timeScale / 100 : ''"
                :disabled="!ready || draft.timeScale === 0"
                @change="setTimeX(Number(($event.target as HTMLInputElement).value))"
              />
              <span>×</span>
            </div>
          </template>
          <template v-else-if="f.kind === 'optional'">
            <div class="optional">
              <input
                class="switch"
                type="checkbox"
                :aria-label="f.title"
                :checked="(draft as Record<string, unknown>)[f.key] !== null"
                :disabled="!ready"
                @change="toggleOptional(f, $event)"
              />
              <input
                type="number"
                :aria-label="f.title + '数值'"
                :min="f.min"
                :max="f.max"
                step="1"
                :value="(draft as Record<string, unknown>)[f.key] ?? ''"
                :disabled="!ready || (draft as Record<string, unknown>)[f.key] === null"
                @change="
                  (draft as Record<string, unknown>)[f.key] = Number(
                    ($event.target as HTMLInputElement).value,
                  )
                "
              />
              <span v-if="f.unit">{{ f.unit }}</span>
            </div>
          </template>
          <template v-else>
            <select
              :aria-label="f.title"
              :value="(draft as Record<string, unknown>)[f.key]"
              :disabled="!ready"
              @change="
                (draft as Record<string, unknown>)[f.key] = Number(
                  ($event.target as HTMLSelectElement).value,
                )
              "
            >
              <option v-for="o in f.options" :key="o.value" :value="o.value">
                {{ o.label }}
              </option>
            </select>
          </template>
          <div v-if="f.kind === 'time' && draft.timeScale !== 0" class="presets">
            <button
              v-for="n in f.presets"
              :key="n"
              type="button"
              :disabled="!ready"
              :aria-pressed="draft.timeScale === n"
              @click="setTimeX(n / 100)"
            >
              {{ n / 100 }}×
            </button>
          </div>
        </div>
      </div>
    </template>
    <template v-if="groupActions.length">
      <div class="grid">
        <div
          v-for="a in groupActions"
          :key="a.kind"
          class="field"
          :data-action="a.kind"
        >
          <div class="grow">
            <b>{{ a.title }}</b>
            <small>{{ a.id }}{{ a.alias ? " / " + a.alias : "" }} · {{ a.risk }}</small>
          </div>
          <button
            type="button"
            :aria-label="'执行 ' + a.title"
            :disabled="!ready"
            @click="openAction(a)"
          >
            <Play />执行
          </button>
        </div>
      </div>
    </template>
    <template v-if="tab === '回执'">
      <p class="readback" aria-label="修改回读">{{ readbackText() }}</p>
      <p v-if="lastResult" class="last" role="status">{{ lastResult }}</p>
      <ul class="receipts" aria-label="修改回执">
        <li v-for="[id, row] in receipts" :key="id">
          <b>{{ id }} · {{ modTitle(id) }}</b>
          <span v-if="row.error" class="bad">{{ row.error }}</span>
          <span v-else>命中 {{ row.hits }}{{ row.value !== undefined ? ` · 值 ${row.value}` : "" }}</span>
        </li>
        <li v-if="!receipts.length">尚无回执</li>
      </ul>
    </template>
    <p v-if="error" role="alert" class="bad">{{ error }}</p>
    <p v-if="tab !== '回执'" class="readback">
      回读：{{ readbackText() }}
      <span v-if="lastResult"> · {{ lastResult }}</span>
    </p>
    <div v-if="groupFields.length" class="flow-row footer">
      <button
        type="button"
        :disabled="!ready || !dirty"
        @click="requestApply"
      >
        <Check />应用修改
      </button>
      <button
        type="button"
        :disabled="!ready || !isActive(applied)"
        @click="restoreDefaults"
      >
        <RotateCcw />恢复默认
      </button>
      <span class="grow"></span>
      <small v-if="!dirty">没有待应用的更改</small>
    </div>
  </section>
  <Modal
    :open="confirming"
    title="确认修改游戏状态"
    @close="confirming = false"
  >
    <p><span class="caution">风险</span> 以下修改会立即写入运行中的游戏进程。</p>
    <ul class="changes">
      <li v-for="line in changes(draft, applied)" :key="line">{{ line }}</li>
    </ul>
    <p>关闭或点击“恢复默认/全部停用”时会按恢复记录尝试还原。</p>
    <div class="flow-row footer">
      <button type="button" class="text" @click="c.stop()">紧急关闭</button>
      <span class="grow"></span>
      <button type="button" autofocus @click="confirming = false">取消</button>
      <button
        type="button"
        class="primary"
        :disabled="!ready || !validMods(draft)"
        @click="apply(true)"
      >
        <Check />确认应用
      </button>
    </div>
  </Modal>
  <Modal
    :open="!!selectedAction"
    :title="selectedAction?.title ?? '执行动作'"
    @close="selectedAction = undefined"
  >
    <template v-if="selectedAction">
      <p><span class="caution">风险</span> {{ selectedAction.risk }}</p>
      <label v-if="selectedAction.target !== 'none'" class="row">
        {{
          selectedAction.target === "item"
            ? "物品 ID"
            : selectedAction.target === "ally"
              ? "目标（选中 / 我方全体 / 实例 ID）"
              : selectedAction.target === "enemy"
                ? "敌方（0 = 任意）"
                : "目标（选中 / 我方全体 / 敌方全体 / 实例 ID）"
        }}
        <select
          v-if="selectedAction.target === 'ally'"
          v-model.number="actionForm.target"
          aria-label="动作目标"
        >
          <option :value="0">选中单位</option>
          <option :value="-1">我方全体</option>
        </select>
        <select
          v-else-if="selectedAction.target === 'any'"
          v-model.number="actionForm.target"
          aria-label="动作目标"
        >
          <option :value="0">选中单位</option>
          <option :value="-1">我方全体</option>
          <option :value="-2">敌方全体</option>
        </select>
        <input
          type="number"
          min="1"
          step="1"
          :aria-label="selectedAction.target === 'item' ? '物品 ID' : '实例 ID（可选）'"
          :placeholder="selectedAction.target === 'item' ? '如 101' : '留空用左侧目标'"
          v-model="actionForm.targetId"
        />
      </label>
      <label v-if="selectedAction.value" class="row">
        {{ selectedAction.value.min }}–{{ selectedAction.value.max }}
        <input
          type="number"
          :min="selectedAction.value.min"
          :max="selectedAction.value.max"
          step="1"
          aria-label="动作数值"
          v-model.number="actionForm.value"
        />
      </label>
      <label v-if="selectedAction.turn" class="row">
        持续回合
        <input
          type="number"
          min="0"
          max="999"
          step="1"
          aria-label="持续回合"
          v-model.number="actionForm.turn"
        />
      </label>
      <label v-if="selectedAction.name" class="row">
        状态枚举名
        <input
          type="text"
          aria-label="状态枚举名"
          placeholder="如 Agility"
          v-model.trim="actionForm.name"
        />
      </label>
      <p v-if="!actionBuild.ok && actionBuild.error" role="alert" class="bad">
        {{ actionBuild.error }}
      </p>
      <p class="readback">目标摘要：{{ actionForm.kind }}</p>
      <div class="flow-row footer">
        <button type="button" class="text" @click="c.stop()">紧急关闭</button>
        <span class="grow"></span>
        <button type="button" autofocus @click="selectedAction = undefined">取消</button>
        <button
          type="button"
          class="primary"
          :disabled="!ready || !actionBuild.ok"
          @click="runAction"
        >
          <Check />执行动作
        </button>
      </div>
    </template>
  </Modal>
</template>
<style scoped>
.mods {
  display: grid;
  gap: 12px;
  min-width: 0;
}
.mods h2 small,
.notice,
.readback,
.last {
  color: var(--muted);
  font-weight: 400;
  font-size: 13px;
}
.notice {
  display: flex;
  gap: 6px;
  align-items: flex-start;
  margin: 0;
}
.notice svg {
  flex: none;
  width: 16px;
  height: 16px;
  color: var(--accent);
  margin-top: 1px;
}
.tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}
.tabs button {
  font-size: 13px;
  padding: 5px 10px;
}
.tabs button[aria-pressed="true"] {
  color: var(--accent);
  background: color-mix(in srgb, var(--accent) 12%, var(--card));
  border-color: var(--accent);
}
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(250px, 1fr));
  gap: 4px 18px;
}
.field {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 10px 0;
  border-top: 1px solid var(--line);
}
.field .grow {
  flex: 1 1 130px;
  min-width: 0;
}
.field small {
  display: block;
  margin-top: 2px;
  color: var(--muted);
  font-size: 12px;
  line-height: 1.45;
}
.time,
.optional {
  display: flex;
  align-items: center;
  gap: 6px;
}
.time input[type="number"],
.optional input[type="number"] {
  width: 78px;
}
.presets {
  flex-basis: 100%;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.presets button {
  font-size: 12px;
  padding: 3px 8px;
}
.presets button[aria-pressed="true"] {
  color: var(--accent);
  border-color: var(--accent);
}
.receipts {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 6px;
  max-height: 240px;
  overflow: auto;
}
.receipts li {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  font-size: 13px;
  padding: 6px 8px;
  background: var(--bg);
  border-radius: 8px;
}
.bad {
  color: #e2574c;
  font-weight: 600;
}
.changes {
  margin: 8px 0;
  padding-left: 18px;
  display: grid;
  gap: 4px;
}
.footer {
  margin-top: 14px;
  flex-wrap: wrap;
}
.caution {
  color: var(--accent);
  font-weight: 600;
}
</style>
