<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from "vue";
import {
  Activity,
  ArrowUpRight,
  Check,
  Gauge,
  Monitor,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Search,
  ChevronDown,
  Power,
  ScanLine,
} from "lucide-vue-next";
import catalog from "../../crates/game-enhancement/data/catalog.json" with { type: "json" };
import Modal from "../Modal.vue";
import DisplayModules from "./DisplayModules.vue";
import LocalTools from "./LocalTools.vue";
import ModsPanel from "./ModsPanel.vue";
import PracticePanel from "./PracticePanel.vue";
import SecurityPanel from "./SecurityPanel.vue";
import type { Controller } from "./useGameEnhancement";
import { defaults, type Options } from "./bridge";
import { normalizeMods, type Mods } from "./mods";
import {
  normalizeSecurity,
  securityActive,
  type Security,
} from "./security";

const props = defineProps<{ control: Controller }>();
const emit = defineEmits<{ settings: []; modal: [open: boolean] }>();
const c = props.control;
const current = computed(() => c.session?.options ?? defaults());
const dialog = ref<number>();
const custom = ref(2);
const paceInput = ref<HTMLInputElement>();
const realSpeed = ref<HTMLInputElement>();
const practiceOpen = ref(false);
const modsOpen = ref(false);
const securityOpen = ref(false);
const realDialog = ref(false);
const guard = ref(false);
const mods = computed(() => normalizeMods(current.value.mods));
const security = computed(() => normalizeSecurity(current.value.security));
const riskBlocked = computed(
  () => !!c.real && c.view?.risk?.level === "blocked",
);
const hasTrials = computed(
  () =>
    current.value.selfCheck &&
    Object.keys(c.session?.practice?.settings ?? {}).length > 0,
);
const query = ref("");
const group = ref("全部");
const records = computed(() =>
  catalog.filter(
    (item) =>
      (group.value === "全部" ||
        (group.value === "自实现"
          ? item.source === "05"
          : group.value === item.category)) &&
      (item.title + item.id)
        .toLowerCase()
        .includes(query.value.trim().toLowerCase()),
  ),
);
const status = computed(() => {
  if (c.error || c.session?.phase === "fault") return "异常";
  if (!c.view) return "正在检查";
  if (c.real && c.canStop) return c.live ? "游戏已连接" : "正在连接游戏";
  const state = c.view.simulated ?? (c.view.running ? "unmanaged" : "idle");
  return {
    idle: "游戏未运行",
    injected: "已注入",
    unmanaged: "未注入",
    fault: "异常",
  }[state];
});
const stage = computed(() => {
  if (c.stopping) return "等待急停确认";
  if (c.pending) return "等待回执";
  const phase = c.session?.phase;
  if (c.real && phase)
    return {
      loading: "等待初始化",
      ready: "游戏就绪",
      active: "已接收配置",
      stopping: "正在停用",
      inert: "已停用",
      fault: "连接中断",
    }[phase];
  if (!phase)
    return c.view?.nativeAvailable ? "可以开始演练" : "演练组件不可用";
  return {
    loading: "正在连接",
    ready: "演练就绪",
    active: "演练中",
    stopping: "关闭中",
    inert: "已停用",
    fault: "演练中断",
  }[phase];
});
const displayPending = computed(
  () =>
    current.value.display.precise !== c.draft.precise ||
    current.value.display.shake !== c.draft.shake,
);
function apply(patch: Partial<Options>, confirmed = false) {
  void c.request("apply", { ...current.value, ...patch }, confirmed);
}
function choosePace(n: number) {
  if (
    c.real ||
    !c.editable ||
    !current.value.selfCheck ||
    !Number.isInteger(n) ||
    n < 1 ||
    n > 10
  )
    return;
  if (n === 1) apply({ pace: 1 });
  else dialog.value = n;
}
function applyMods(next: Mods, confirmed = false) {
  apply({ mods: next }, confirmed);
}
function applySecurity(next: Security, confirmed = false) {
  apply({ security: next }, confirmed);
}
function shortcut(e: KeyboardEvent) {
  if (e.repeat || e.isComposing || !e.ctrlKey || e.metaKey) return;
  if (e.code !== "KeyS" && e.code !== "Backspace") return;
  if (!document.hasFocus()) {
    c.noteShortcut(false, "面板未聚焦");
    return;
  }
  if (c.real) {
    if (e.altKey && !e.shiftKey && e.code === "Backspace") {
      e.preventDefault();
      c.noteShortcut(true, "急停");
      void c.stop();
      return;
    }
    if (e.code !== "KeyS" || e.altKey || !c.live || !c.editable) {
      c.noteShortcut(false, "会话不可编辑");
      return;
    }
    if (document.querySelector(".scrim")) {
      c.noteShortcut(false, "对话框已打开");
      return;
    }
    e.preventDefault();
    if (e.shiftKey) {
      c.noteShortcut(true, "聚焦倍率");
      realSpeed.value?.focus();
      return;
    }
    c.noteShortcut(true, "切换变速");
    if (mods.value.timeScale !== 0)
      applyMods({ ...mods.value, action: null, timeScale: 0 }, true);
    else realDialog.value = true;
    return;
  }
  if (!c.live) {
    c.noteShortcut(false, "无活动会话");
    return;
  }
  if (e.altKey && !e.shiftKey && e.code === "Backspace") {
    e.preventDefault();
    c.noteShortcut(true, "急停");
    void c.stop();
    return;
  }
  if (
    e.code !== "KeyS" ||
    e.altKey ||
    !c.editable ||
    !current.value.selfCheck ||
    document.querySelector(".scrim") ||
    (e.target as HTMLElement)?.closest(
      "input:not([type=checkbox]),select,textarea,[contenteditable]",
    )
  ) {
    c.noteShortcut(false, "自检未开启或输入框聚焦");
    return;
  }
  e.preventDefault();
  c.noteShortcut(true, e.shiftKey ? "聚焦倍率" : "切换变速");
  if (e.shiftKey) paceInput.value?.focus();
  else choosePace(current.value.pace === 1 ? custom.value : 1);
}
window.addEventListener("keydown", shortcut);
onBeforeUnmount(() => window.removeEventListener("keydown", shortcut));
watch(
  () => c.session?.sessionId,
  () => {
    custom.value = 2;
    dialog.value = undefined;
  },
);
watch(
  () => current.value.pace,
  (n) => {
    if (n > 1) custom.value = n;
  },
  { immediate: true },
);
function selfCheck(event: Event) {
  // Keep the checkbox on the last confirmed value while the request is pending.
  (event.target as HTMLInputElement).checked = current.value.selfCheck;
  if (current.value.pace !== 1 || hasTrials.value) dialog.value = 0;
  else apply({ selfCheck: !current.value.selfCheck });
}
function confirm() {
  if (dialog.value === 0) apply({ pace: 1, selfCheck: false });
  else if (dialog.value) apply({ pace: dialog.value }, true);
  dialog.value = undefined;
}
watch([dialog, practiceOpen, modsOpen, securityOpen, realDialog], ([n, open, m, s, r]) =>
  emit("modal", open || m || s || r || n !== undefined),
);
watch(
  () => c.editable,
  (ok) => {
    if (!ok) {
      dialog.value = undefined;
      realDialog.value = false;
    }
  },
);
onBeforeUnmount(() => emit("modal", false));
</script>
<template>
  <div class="flow-page game-page">
    <div class="flow-row game-actions">
      <h1 class="grow">游戏增强</h1>
      <button class="text" :disabled="c.checking" @click="c.refresh(true)">
        <ScanLine />{{ c.checking ? "检查中" : "检查环境" }}
      </button>
      <button class="stop" :disabled="!c.canStop" @click="c.stop()">
        <Power />紧急关闭
      </button>
    </div>
    <section class="card monitor" :class="{ live: c.live }">
      <div class="flow-row">
        <span class="signal"><Activity /></span>
        <div class="grow">
          <div class="game-status" role="status">
            {{ status }}<small v-if="c.view?.simulated">浏览器模拟</small>
          </div>
          <p v-if="c.real && c.canStop">实机会话 · 每项效果以命中回执为准</p>
          <p v-else-if="c.view?.running && !c.view.simulated">
            检测到游戏进程，工具箱未接管。
          </p>
          <p v-else>仅在独立环境中演练，不会改变游戏。</p>
        </div>
        <button
          v-if="!c.canStop"
          class="primary"
          :disabled="!c.view?.nativeAvailable || c.pending"
          @click="c.request('preview')"
        >
          {{ c.session ? "重新演练" : "开始离线演练" }}<ArrowUpRight />
        </button>
        <button v-else :disabled="!c.editable" @click="c.request('pause')">
          <Square />全部停用
        </button>
      </div>
      <div class="metrics">
        <div>
          <small>游戏目录</small>
          <b v-if="c.view?.installed">文件齐全</b>
          <button v-else class="text" @click="emit('settings')">
            前往设置<ArrowUpRight />
          </button>
        </div>
        <div>
          <small>框架痕迹</small
          ><b>{{
            c.view?.traces.join(" · ") ||
            (c.view?.installed ? "未发现" : "未检查")
          }}</b>
        </div>
        <div>
          <small>{{ c.real ? "游戏宿主" : "离线宿主" }}</small
          ><b>{{ stage }}</b>
        </div>
        <div>
          <small>{{ c.real ? "宿主事件" : "模拟事件" }}</small
          ><b class="digits">{{ c.session?.events ?? "—" }}</b>
        </div>
      </div>
      <p
        role="alert"
        v-if="c.stopWarning || c.session?.error || c.error"
        class="warning"
      >
        {{ c.stopWarning || c.session?.error || c.error }}
      </p>
      <p v-else-if="c.session?.phase === 'inert'" role="status">
        {{
          c.real
            ? "实机会话已结束。"
            : "本次演练已锁定。重新演练后，修改和自检默认关闭。"
        }}
      </p>
      <label v-if="c.view?.realEnabled !== undefined" class="row consent">
        <span
          >允许下次启动游戏时加载增强组件
          <small
            >仅限本安装。关闭许可不影响当前会话，立即停用请使用上方按钮。</small
          ></span
        >
        <input
          class="switch"
          type="checkbox"
          aria-label="允许下次加载"
          :checked="c.view.realEnabled"
          :disabled="
            c.pending || (!c.view.nativeAvailable && !c.view.realEnabled)
          "
          @change="
            ($event.target as HTMLInputElement).checked = !!c.view?.realEnabled;
            c.consent(!c.view?.realEnabled);
          "
        />
      </label>
    </section>
    <div class="pair">
      <section class="card section">
        <h2><Monitor />增强<small>显示偏好</small></h2>
        <label class="row">
          <span>精准胜率</span>
          <span class="sample">{{ c.draft.precise ? "76.4%" : "优势" }}</span>
          <input
            class="switch"
            type="checkbox"
            aria-label="精准胜率"
            v-model="c.draft.precise"
            :disabled="!c.view || c.saving"
          />
        </label>
        <div class="amplitude">
          <div class="row">
            <label for="ge-shake">镜头震动幅度</label
            ><output for="ge-shake">{{ c.draft.shake }}%</output>
            <input
              class="switch"
              aria-label="减弱震动"
              type="checkbox"
              :disabled="!c.view || c.saving"
              :checked="c.draft.shake < 100"
              @change="c.draft.shake = c.draft.shake === 100 ? 0 : 100"
            />
          </div>
          <input
            id="ge-shake"
            type="range"
            min="0"
            max="100"
            step="5"
            v-model.number="c.draft.shake"
            :disabled="!c.view || c.saving"
          />
        </div>
        <div class="row actions">
          <button :disabled="!c.dirty || c.saving" @click="c.save()">
            {{ c.saving ? "正在保存" : c.dirty ? "保存偏好" : "偏好已保存" }}
          </button>
          <button
            :disabled="!c.editable || !displayPending"
            @click="apply({ display: { ...c.draft } })"
          >
            {{
              c.live && !displayPending
                ? "已同步"
                : c.real && c.live
                  ? "应用到游戏"
                  : "应用到演练"
            }}
          </button>
        </div>
      </section>
      <LocalTools v-if="c.real && c.canStop" :control="c" />
      <section v-else class="card section">
        <h2><Gauge />修改<small>仅本次演练</small></h2>
        <div class="row">
          <span>模拟速度 <small>M02 / A08</small></span>
          <strong class="digits">{{ current.pace }}<span>×</span></strong>
        </div>
        <div class="pace" role="group" aria-label="模拟速度">
          <button
            v-for="n in [1, 2, 3, 5, 10]"
            :key="n"
            :aria-pressed="current.pace === n"
            :disabled="!c.editable || !current.selfCheck || current.pace === n"
            @click="choosePace(n)"
          >
            {{ n }}×
          </button>
        </div>
        <div v-if="current.selfCheck" class="row pace-input">
          <label for="practice-pace">自定义</label>
          <input
            id="practice-pace"
            type="number"
            min="1"
            max="10"
            step="1"
            v-model.number="custom"
            ref="paceInput"
            :disabled="!c.editable"
          />
          <button
            :disabled="
              !c.editable ||
              !Number.isInteger(custom) ||
              custom < 1 ||
              custom > 10 ||
              current.pace === custom
            "
            @click="choosePace(custom)"
          >
            应用倍率
          </button>
        </div>
        <p v-if="current.selfCheck">
          虚拟时间 {{ (c.session?.practice?.elapsedMs ?? 0) / 1000 }} 秒 ·
          Ctrl+S 切换 · Ctrl+Shift+S 设速 · Ctrl+Alt+退格 急停
        </p>
        <p>
          {{
            !c.live
              ? "开始演练后，可在安全区开启面板自检。"
              : !current.selfCheck
                ? "请先开启面板自检，再选择速度。"
                : "风险 · 时间缩放影响延迟和探索距离。仅演练生效，停用后恢复 1×。"
          }}
        </p>
      </section>
    </div>
    <PracticePanel
      v-if="
        !c.real &&
        c.live &&
        !c.stopping &&
        current.selfCheck &&
        c.session?.practice
      "
      :control="c"
      :key="c.session.sessionId"
      @modal="practiceOpen = $event"
    />
    <ModsPanel
      v-if="c.real && c.canStop"
      :control="c"
      :locked="guard || riskBlocked"
      @modal="modsOpen = $event"
    />
    <DisplayModules :control="c" />
    <LocalTools v-if="!c.real || !c.canStop" :control="c" />
    <section class="card section">
      <h2><ShieldCheck />安全<small>当前会话</small></h2>
      <div class="row">
        <div class="grow">
          <b>面板自检</b>
          <p>
            {{
              c.real
                ? "自检仅供离线演练。"
                : "开启后可演练行为修改。关闭时复位速度并清空演练选项。"
            }}
          </p>
        </div>
        <input
          class="switch"
          aria-label="面板自检"
          type="checkbox"
          :checked="current.selfCheck"
          :disabled="!c.editable || c.real"
          @change="selfCheck"
        />
      </div>
      <div class="row">
        <div class="grow">
          <b>A32 · 防误触锁定</b>
          <p>
            锁定后“修改”区不可操作，仍保留急停与导航。仅面板 UI 防护，不拦截游戏输入。
          </p>
        </div>
        <input
          class="switch"
          type="checkbox"
          aria-label="防误触锁定"
          v-model="guard"
        />
      </div>
      <p class="hint">
        S07 面板内热键仅在面板聚焦时生效：Ctrl+S 切换变速 · Ctrl+Shift+S
        定位倍率输入 · Ctrl+Alt+退格 急停；全局急停热键由 Rust 侧
        RegisterHotKey 独立线程注册，不依赖页面焦点。
      </p>
    </section>
    <SecurityPanel
      :control="c"
      :security="security"
      :apply-security="applySecurity"
      @modal="securityOpen = $event"
    />
    <details class="card library">
      <summary>
        <SlidersHorizontal />功能目录<small
          >{{ catalog.length }} 条调研记录 · 仅供查阅</small
        ><ChevronDown />
      </summary>
      <div class="flow-row">
        <label class="search grow"
          ><Search /><input
            v-model="query"
            aria-label="搜索功能"
            placeholder="搜索名称或编号"
        /></label>
        <select v-model="group" aria-label="功能分类">
          <option
            v-for="g in ['全部', '增强', '修改', '安全', '自实现']"
            :key="g"
          >
            {{ g }}
          </option>
        </select>
      </div>
      <div class="records">
        <div v-for="item in records" :key="item.id" class="row">
          <small>{{ item.id }}</small
          ><span class="grow">{{ item.title }}</span
          ><small
            >{{ item.category }} ·
            {{ item.source === "05" ? "自实现" : "矩阵" }}</small
          >
        </div>
        <p v-if="!records.length">没有匹配的记录</p>
      </div>
    </details>
  </div>
  <Modal
    :open="dialog !== undefined"
    :title="dialog ? '更改模拟速度' : '关闭面板自检'"
    @close="dialog = undefined"
  >
    <p>
      {{
        dialog
          ? "将模拟速度设为 " + dialog + "×，仅本次离线演练有效。"
          : "关闭自检会清空所有演练选项，并将模拟速度恢复为 1×。"
      }}
    </p>
    <div class="flow-row confirm">
      <button class="text" @click="c.stop()">紧急关闭</button>
      <span class="grow"></span
      ><button autofocus @click="dialog = undefined">取消</button>
      <button class="primary" @click="confirm"><Check />确认</button>
    </div>
  </Modal>
  <Modal
    :open="realDialog"
    title="开启全局变速"
    @close="realDialog = false"
  >
    <p>
      将 Unity 全局时间倍率设为 2×，影响演出、冷却、判定与探索距离。可在“修改 → 时间”中调整或关闭；Ctrl+S 再次切换会恢复原值。
    </p>
    <div class="flow-row confirm">
      <button class="text" @click="c.stop()">紧急关闭</button>
      <span class="grow"></span>
      <button autofocus @click="realDialog = false">取消</button>
      <button
        class="primary"
        :disabled="!c.editable"
        @click="
          applyMods({ ...mods, action: null, timeScale: 200 }, true);
          realDialog = false;
        "
      >
        <Check />确认 2×
      </button>
    </div>
  </Modal>
</template>
<style scoped>
.game-page {
  --accent: #94d9c3;
  --warning: #ffab9c;
  padding-top: 6px;
  gap: 14px;
}
:root[data-mode="light"] .game-page {
  --accent: #126b57;
  --warning: #ab3429;
}
.consent {
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px solid var(--line);
}
.consent small {
  display: block;
  font-weight: 400;
}
.monitor {
  background:
    linear-gradient(
      115deg,
      color-mix(in srgb, var(--accent) 7%, transparent),
      transparent 60%
    ),
    var(--card);
}
.signal {
  display: grid;
  place-items: center;
  border-radius: 50%;
  width: 44px;
  height: 44px;
  background: var(--hover);
  color: var(--muted);
}
.signal svg {
  width: 23px;
  height: 23px;
}
.live .signal,
.live .digits,
.sample {
  color: var(--accent);
}
.live .signal {
  background: color-mix(in srgb, var(--accent) 13%, transparent);
}
.game-actions {
  position: sticky;
  top: 0;
  z-index: 2;
  background: var(--bg);
  padding: 6px 0;
}
.game-status {
  font-weight: 600;
  font-size: 19px;
  display: flex;
  align-items: center;
  gap: 10px;
}
.game-status small {
  font-weight: 400;
}
.metrics {
  display: grid;
  grid-template-columns: 1fr 1.5fr 1.2fr 0.75fr;
  border-top: 1px solid var(--line);
  margin-top: 16px;
  padding-top: 13px;
  gap: 14px;
}
.metrics > div {
  display: grid;
  gap: 4px;
  justify-items: start;
  align-content: start;
  overflow-wrap: anywhere;
}
.metrics button {
  padding: 0;
  color: var(--fg);
}
.metrics b {
  font-size: 13px;
}
.warning,
.stop:not(:disabled) {
  color: var(--warning);
}
.monitor > p {
  margin-top: 12px;
}
.pair {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
}
.section {
  display: flex;
  flex-direction: column;
  gap: 15px;
  min-width: 0;
}
h2 small {
  margin-left: auto;
  font-weight: 400;
}
h2 svg {
  color: var(--muted);
}
.row,
.reserved,
summary,
.search {
  display: flex;
  align-items: center;
  gap: 12px;
}
.row {
  justify-content: space-between;
}
.digits,
output {
  font-variant-numeric: tabular-nums;
}
strong {
  font-size: 27px;
  font-weight: 500;
  line-height: 1;
}
strong span {
  font-size: 19px;
  color: var(--muted);
}
.sample {
  font-size: 13px;
  margin-left: auto;
}
.amplitude input[type="range"] {
  width: 100%;
  display: block;
  accent-color: var(--fg);
  padding: 0;
  margin: 8px 0 0;
  cursor: pointer;
}
output {
  font-size: 13px;
  color: var(--muted);
}
.actions {
  margin-top: auto;
  justify-content: flex-start;
  flex-wrap: wrap;
  gap: 8px;
}
.actions button,
.pace button {
  font-size: 13px;
  padding: 6px 11px;
}
.pace {
  display: flex;
  padding: 4px;
  gap: 3px;
  border-radius: 10px;
  background: var(--bg);
}
.pace button {
  flex: 1;
  min-width: 0;
  padding-inline: 3px;
  border-color: transparent;
  background: transparent;
  color: var(--muted);
}
.pace-input {
  flex-wrap: wrap;
  gap: 6px;
}
.pace-input input {
  width: 64px;
}
.pace button[aria-pressed="true"] {
  background: var(--hover);
  color: var(--fg);
  opacity: 1;
  border-color: var(--stroke);
}
.reserved {
  border-top: 1px solid var(--line);
  padding-top: 12px;
  flex-wrap: wrap;
}
.reserved span {
  font-size: 12px;
  color: var(--muted);
  padding: 2px 8px;
  background: var(--hover);
  border-radius: 5px;
}
summary {
  cursor: pointer;
  font-weight: 600;
}
summary small {
  margin-left: auto;
  font-weight: 400;
}
summary::-webkit-details-marker {
  display: none;
}
details[open] summary {
  margin-bottom: 16px;
}
details[open] summary svg:last-child {
  transform: rotate(180deg);
}
.search {
  position: relative;
}
.search svg {
  position: absolute;
  left: 10px;
  color: var(--muted);
}
.search input {
  padding-left: 34px;
}
select {
  width: 115px;
}
.records {
  margin-top: 12px;
  max-height: 290px;
  overflow: auto;
}
.records > div {
  padding: 10px;
  border-bottom: 1px solid var(--line);
}
.confirm {
  margin-top: 24px;
}
@container (max-width:700px) {
  .game-page .card {
    padding: 15px;
  }
  .metrics {
    grid-template-columns: 0.9fr 1.4fr 1.3fr 0.8fr;
  }
  .section {
    gap: 12px;
  }
}
@container (max-width:550px) {
  .pair,
  .metrics {
    grid-template-columns: 1fr;
  }
}
</style>
