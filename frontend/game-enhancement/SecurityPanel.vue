<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from "vue";
import { Check, RotateCcw, ShieldCheck, TriangleAlert } from "lucide-vue-next";
import Modal from "../Modal.vue";
import type { Controller } from "./useGameEnhancement";
import { normalizeMods, fields, actions } from "./mods";
import {
  coverage,
  defaultSecurity,
  domains,
  impactFor,
  inputModeName,
  normalizeSecurity,
  sameSecurity,
  securityActive,
  securityChanges,
  statusLabel,
  validSecurity,
  type Security,
} from "./security";

const props = defineProps<{
  control: Controller;
  security: Security;
  applySecurity: (next: Security, confirmed?: boolean) => void;
}>();
const emit = defineEmits<{ modal: [open: boolean] }>();
const c = props.control;
const applied = computed(() => normalizeSecurity(props.security));
const draft = ref<Security>(normalizeSecurity(props.security));
const confirming = ref(false);
const error = ref("");
const ready = computed(() => c.real && c.editable && !!c.session);
const dirty = computed(() => !sameSecurity(applied.value, draft.value));
const diffs = computed(() => securityChanges(applied.value, draft.value));

function resetDraft() {
  draft.value = normalizeSecurity(props.security);
  error.value = "";
}
watch(
  () => `${c.session?.sessionId}:${c.session?.revision}`,
  () => {
    resetDraft();
    confirming.value = false;
  },
  { immediate: true },
);
watch(
  () => c.editable,
  (ok) => {
    if (!ok) confirming.value = false;
  },
);
watch(confirming, (open) => emit("modal", open));
onBeforeUnmount(() => emit("modal", false));

const receipts = computed(() => c.session?.feedback?.receipts ?? {});
const status = computed(() => c.session?.feedback?.security);
function receiptText(id: string) {
  const row = receipts.value[id];
  if (!row) return "未启用";
  return row.error ? `失败 · ${row.error}` : `命中 ${row.hits}`;
}
function setMode(mode: number) {
  if (!ready.value) return;
  draft.value = {
    ...draft.value,
    input: { ...draft.value.input, mode },
  };
}
function setDomain(key: "input" | "battleReport" | "settlement" | "stage" | "rpg" | "other", on: boolean) {
  if (!ready.value) return;
  draft.value = {
    ...draft.value,
    outbound: { ...draft.value.outbound, [key]: on },
  };
}
function setPanelCheck(on: boolean) {
  if (!ready.value) return;
  draft.value = { ...draft.value, panelCheck: on };
}
function setCount(
  key: "mouseReal" | "mouseSynth" | "keyReal" | "keySynth",
  value: number,
) {
  draft.value = {
    ...draft.value,
    input: { ...draft.value.input, [key]: value },
  };
}
function setJitter(value: number) {
  draft.value = {
    ...draft.value,
    input: { ...draft.value.input, jitter: value },
  };
}
function requestApply() {
  if (!ready.value || !dirty.value) return;
  if (!validSecurity(draft.value)) {
    error.value = "安全参数超出允许范围";
    return;
  }
  error.value = "";
  confirming.value = true;
}
function confirmApply() {
  if (!ready.value || !validSecurity(draft.value)) return;
  confirming.value = false;
  props.applySecurity({ ...draft.value }, true);
}
function restoreDefaults() {
  if (!ready.value) return;
  draft.value = defaultSecurity();
  error.value = "";
  props.applySecurity(defaultSecurity(), false);
}
const risk = computed(() => c.view?.risk);
const riskText = computed(() => {
  const r = risk.value;
  if (!r || r.level === "ok") return "环境检查：正常";
  const reasons: Record<string, string> = {
    unverified_loader: "检测到未验证的加载器痕迹，真实会话中的修改项已限制（S06）",
    loader_trace: "检测到加载器残留痕迹，共存未验证",
    online_unverified: "真实会话可能处于联网状态，修改项的上报影响未验证（S10）",
  };
  const text = r.reasons.map((x) => reasons[x] ?? "存在未验证的环境条件").join("；");
  return `${r.level === "blocked" ? "风险环境（已限制）" : "注意"}：${text}`;
});
const hotkey = computed(() => c.view?.hotkey);
const hotkeyEnabled = computed(() => hotkey.value?.enabled ?? true);
const hotkeyText = computed(() => {
  const h = hotkey.value;
  if (!h) return "未查询";
  if (!h.enabled) return "已关闭（仅面板内热键生效）";
  if (h.registered) return `已注册 · 累计触发 ${h.presses} 次`;
  if (h.conflict) return "冲突：组合键被其他程序占用";
  return `注册失败${h.lastError ? `（${h.lastError}）` : ""}`;
});
const activeModIds = computed(() => {
  const m = normalizeMods(c.session?.options.mods);
  const ids: string[] = [];
  for (const f of fields) {
    const v = (m as Record<string, unknown>)[f.key];
    const on =
      f.kind === "switch"
        ? !!v
        : f.kind === "time"
          ? v !== 0 && v !== 100
          : f.kind === "optional"
            ? v !== null && v !== undefined
            : (v ?? 0) !== 0;
    if (on) {
      ids.push(f.id);
      if (f.alias) ids.push(f.alias);
    }
  }
  if (m.action) {
    const def = actions.find((a) => a.kind === m.action?.kind);
    if (def) {
      ids.push(def.id);
      if (def.alias) ids.push(def.alias);
    }
  }
  return [...new Set(ids)];
});
const impacts = computed(() => impactFor(activeModIds.value));
const outboundOn = computed(() => {
  const o = draft.value.outbound;
  return o.input || o.battleReport || o.settlement || o.stage || o.rpg || o.other;
});
</script>

<template>
  <section class="card section security" aria-label="安全设置">
    <div class="flow-row">
      <h2 class="grow">
        <ShieldCheck />输入统计与出网
        <small>默认全部关闭 · 仅真实会话可应用</small>
      </h2>
      <small v-if="!c.real">离线演练不接受安全参数</small>
      <small v-else-if="!ready">等待会话可编辑</small>
      <small v-else>{{ securityActive(applied) ? "已启用安全项" : "未启用" }}</small>
    </div>

    <p class="risk" :class="risk?.level || 'ok'" role="status" aria-label="风险环境">
      <TriangleAlert v-if="risk && risk.level !== 'ok'" />
      {{ riskText }}
    </p>

    <div class="grid">
      <!-- S07 global emergency hotkey -->
      <div class="tile" aria-label="全局急停热键状态">
        <div class="row">
          <div class="grow">
            <b>S07 · 全局急停热键</b>
            <p>
              {{ hotkey?.combo || "Ctrl+Alt+Backspace" }} 由 Rust 侧
              RegisterHotKey 在独立线程注册，不依赖页面焦点与任务队列；触发时同步急停并优先于普通命令。
            </p>
            <p class="state" :class="{ bad: hotkey?.conflict || (hotkey?.enabled && !hotkey?.registered) }">
              {{ hotkeyText }}
            </p>
          </div>
          <input
            class="switch"
            type="checkbox"
            aria-label="全局急停热键"
            :checked="hotkeyEnabled"
            :disabled="c.pending"
            @change="($event.target as HTMLInputElement).checked = hotkeyEnabled; c.setHotkey(!hotkeyEnabled)"
          />
        </div>
      </div>
      <div class="tile" aria-label="面板诊断与隐私">
        <b>S11 · 面板输入诊断</b>
        <p>
          面板快捷键（Ctrl+S / Ctrl+Shift+S / Ctrl+Alt+退格）：已响应 {{ c.shortcuts.handled }} ·
          已忽略 {{ c.shortcuts.ignored }} · 最近：{{ c.shortcuts.reason || "—" }}
        </p>
        <p>
          S09 · 日志仅写固定事件令牌与计数，不含账号、令牌、原始按键或请求正文；本地覆盖基线
          {{ coverage.length }} 条，其中部分覆盖
          {{ coverage.filter((x) => x.status === "partial").length }} 条、未覆盖
          {{ coverage.filter((x) => x.status === "none").length }} 条。
        </p>
      </div>
    </div>

    <!-- X01 input statistics -->
    <div class="tile" aria-label="输入来源统计一致性 X01">
      <div class="row">
        <div class="grow">
          <b>X01 · 输入来源统计一致性修正</b>
          <p>
            重做输入反检测：通过 HookRegistry 按导出名挂钩 CommonLib 的 4 个计数、2
            个比例与 1 个拦截检测 getter。关闭=默认；自动=保留真实计数，仅把合成计数/比例/拦截位归零；手动=按窗口给出一致、单调且受抖动上限约束的自定义计数，比例由计数派生。
          </p>
          <p class="state" :class="{ bad: receipts.X01?.error }">
            回读：{{ inputModeName(status?.inputMode ?? 0) }} ·
            {{ status?.inputReady ? "已安装" : "未安装" }} ·
            X01 {{ receiptText("X01") }}
            <template v-if="status?.inputMode === 2">
              · 快照 鼠 {{ status?.mouseReal ?? 0 }}/{{ status?.mouseSynth ?? 0 }} · 键
              {{ status?.keyReal ?? 0 }}/{{ status?.keySynth ?? 0 }}
            </template>
          </p>
        </div>
        <select
          aria-label="输入统计模式"
          :value="draft.input.mode"
          :disabled="!ready"
          @change="setMode(Number(($event.target as HTMLSelectElement).value))"
        >
          <option :value="0">关闭（默认）</option>
          <option :value="1">自动（合成归零）</option>
          <option :value="2">手动（自定义抖动）</option>
        </select>
      </div>
      <div v-if="draft.input.mode === 2" class="manual">
        <label
          >鼠标真实<input
            type="number"
            aria-label="鼠标真实计数"
            min="0"
            :max="1_000_000_000"
            :value="draft.input.mouseReal"
            :disabled="!ready"
            @input="setCount('mouseReal', Number(($event.target as HTMLInputElement).value))"
        /></label>
        <label
          >鼠标合成<input
            type="number"
            aria-label="鼠标合成计数"
            min="0"
            :max="1_000_000_000"
            :value="draft.input.mouseSynth"
            :disabled="!ready"
            @input="setCount('mouseSynth', Number(($event.target as HTMLInputElement).value))"
        /></label>
        <label
          >键盘真实<input
            type="number"
            aria-label="键盘真实计数"
            min="0"
            :max="1_000_000_000"
            :value="draft.input.keyReal"
            :disabled="!ready"
            @input="setCount('keyReal', Number(($event.target as HTMLInputElement).value))"
        /></label>
        <label
          >键盘合成<input
            type="number"
            aria-label="键盘合成计数"
            min="0"
            :max="1_000_000_000"
            :value="draft.input.keySynth"
            :disabled="!ready"
            @input="setCount('keySynth', Number(($event.target as HTMLInputElement).value))"
        /></label>
        <label
          >抖动上限 %<input
            type="number"
            aria-label="抖动上限"
            min="0"
            max="50"
            :value="draft.input.jitter"
            :disabled="!ready"
            @input="setJitter(Number(($event.target as HTMLInputElement).value))"
        /></label>
      </div>
      <p class="warn">
        手动模式按用户选择覆盖统计读数（含真实计数），仅在你明确需要时启用；自动模式不修改真实计数。改动不会隐藏真实按键在游戏逻辑中的作用。
      </p>
    </div>

    <!-- X02 outbound normalisation -->
    <div class="tile" aria-label="出网数据净化 X02">
      <b>X02 · 出网数据净化 / 伪造</b>
      <p>
        默认保守关闭。净化项在游戏上报构造路径内按域生效；未在真实服务器验证，不宣称完整覆盖。战报域改为“净化/伪造日志内容后照常上传”（不再跳过发送）；结算/关卡结算/RPG 域分别净化对应请求字段，仍存在的未覆盖项见覆盖基线。
      </p>
      <div class="domains">
        <label v-for="d in domains" :key="d.key" class="domain">
          <span class="grow">
            <b>{{ d.title }} <small>{{ d.id }}</small></b>
            <small>{{ d.detail }}</small>
            <em :class="{ bad: receipts[d.id]?.error }">{{ receiptText(d.id) }}</em>
          </span>
          <input
            class="switch"
            type="checkbox"
            :aria-label="'出网净化·' + d.title"
            :checked="(draft.outbound as Record<string, boolean>)[d.key]"
            :disabled="!ready"
            @change="setDomain(d.key as 'input' | 'battleReport' | 'settlement' | 'stage' | 'rpg' | 'other', ($event.target as HTMLInputElement).checked)"
          />
        </label>
      </div>
      <p v-if="outboundOn" class="warn">
        出网净化会改变发送到游戏服务器的数据；仅在明确知情时开启，可逐域关闭。与修改项同时启用时，未覆盖字段仍可能上报异常。
      </p>
    </div>

    <!-- Panel self-check & S10 impact -->
    <div class="tile">
      <div class="row">
        <div class="grow">
          <b>S06 / S10 · 实机自检与数据影响提示</b>
          <p>
            开启后，真实会话中已启用模块的回执出现错误时，监管线程自动发送一次暂停（全部选项恢复默认）并记录 auto_pause；风险环境（未验证加载器 + 真机）由宿主拒绝修改项。
          </p>
        </div>
        <input
          class="switch"
          type="checkbox"
          aria-label="实机自检"
          :checked="draft.panelCheck"
          :disabled="!ready"
          @change="setPanelCheck(($event.target as HTMLInputElement).checked)"
        />
      </div>
      <div class="impact">
        <b>当前修改项的上报影响（S10 · 只做静态提示，不采集载荷）</b>
        <p v-if="!activeModIds.length">当前未启用修改项。</p>
        <ul v-else>
          <li v-for="row in impacts" :key="row.id">
            {{ row.id }} {{ row.title }} → {{ row.item }} · {{ statusLabel(row) }}
          </li>
        </ul>
        <small v-if="impacts.some((x) => x.status === 'none' || x.status === 'partial')">
          仍有部分或未覆盖字段；覆盖基线见 docs/game-enhancement/07-security-coverage.md。
        </small>
      </div>
    </div>

    <p v-if="error" class="bad" role="alert">{{ error }}</p>
    <div class="row footer">
      <button :disabled="!dirty || !ready" @click="requestApply">应用安全设置</button>
      <button :disabled="!ready" @click="restoreDefaults">
        <RotateCcw />恢复安全默认
      </button>
      <small v-if="dirty && ready">有未应用的安全设置改动</small>
    </div>

    <Modal :open="confirming" title="确认安全设置" @close="confirming = false">
      <p>以下安全项会改变统计读数或发送到服务器的数据：</p>
      <ul class="changes">
        <li v-for="line in diffs" :key="line">{{ line }}</li>
      </ul>
      <p class="warn">
        默认全部关闭；手动输入统计会覆盖真实计数；出网净化仅覆盖已验证字段，未在真实服务器验证。
      </p>
      <div class="row footer">
        <button type="button" autofocus @click="confirming = false">取消</button>
        <button class="primary" type="button" @click="confirmApply">
          <Check />确认安全应用
        </button>
      </div>
    </Modal>
  </section>
</template>

<style scoped>
.security {
  display: grid;
  gap: 12px;
  min-width: 0;
}
.security h2 {
  display: flex;
  align-items: center;
  gap: 8px;
}
.security h2 small {
  color: var(--muted);
  font-weight: 400;
  margin-left: 6px;
}
.grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}
.tile {
  border: 1px solid var(--line);
  border-radius: 10px;
  padding: 10px 12px;
  display: grid;
  gap: 6px;
  background: var(--bg);
  min-width: 0;
}
.tile p,
.tile small {
  color: var(--muted);
  font-size: 12px;
  line-height: 1.55;
  margin: 0;
}
.tile .state {
  color: var(--fg);
}
.row {
  display: flex;
  align-items: center;
  gap: 10px;
}
.grow {
  flex: 1;
  min-width: 0;
}
.risk {
  margin: 0;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--bg);
  border: 1px solid var(--line);
  color: var(--muted);
  font-size: 12px;
}
.risk.caution {
  color: var(--accent);
  border-color: var(--accent);
}
.risk.blocked {
  color: #e2574c;
  border-color: #e2574c;
  font-weight: 600;
}
.manual {
  display: grid;
  grid-template-columns: repeat(5, minmax(0, 1fr));
  gap: 8px;
}
.manual label {
  display: grid;
  gap: 4px;
  font-size: 12px;
  color: var(--muted);
}
.manual input {
  width: 100%;
  min-width: 0;
}
.domains {
  display: grid;
  gap: 6px;
}
.domain {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 8px;
  background: var(--card);
}
.domain em {
  font-style: normal;
  font-size: 12px;
  color: var(--muted);
}
.domain em.bad,
.bad {
  color: #e2574c;
  font-weight: 600;
}
.warn {
  color: var(--accent);
  font-size: 12px;
  line-height: 1.55;
  margin: 0;
}
.impact ul {
  margin: 6px 0 0;
  padding-left: 18px;
  max-height: 170px;
  overflow: auto;
  font-size: 12px;
  color: var(--muted);
}
.footer {
  flex-wrap: wrap;
}
.changes {
  margin: 8px 0;
  padding-left: 18px;
  display: grid;
  gap: 4px;
}
@container (max-width: 700px) {
  .grid,
  .manual {
    grid-template-columns: 1fr;
  }
}
</style>
