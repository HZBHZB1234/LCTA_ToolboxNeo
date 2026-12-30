<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import {
  Check,
  ChevronRight,
  CircleAlert,
  Monitor,
  OctagonX,
  RefreshCw,
  RotateCcw,
  Save,
  Shield,
  SlidersHorizontal,
  TriangleAlert,
} from "lucide-vue-next";
import Modal from "../Modal.vue";
import ConnectionPanel from "./ConnectionPanel.vue";
import DisplayPanel from "./DisplayPanel.vue";
import ModList from "./ModList.vue";
import SecurityPanel from "./SecurityPanel.vue";
import type { FeatureId, Options } from "./bridge";
import { errorText, recordWarning } from "./options";
import { useEnhancement } from "./useEnhancement";
import "./page.css";

const emit = defineEmits<{ modal: [open: boolean]; settings: [] }>();
const {
  page,
  draft,
  busy,
  review,
  note,
  failure,
  errors,
  blocked,
  unsaved,
  unapplied,
  invalid,
  row,
  refresh,
  consent,
  reset,
  save,
  apply,
  confirm,
  stop,
  pause,
  hotkey,
} = useEnhancement();
defineExpose({ refresh });
watch(review, (v) => emit("modal", !!v));

const tabs = [
  { id: "display", title: "画面与体验", icon: Monitor },
  { id: "mods", title: "游戏修改", icon: SlidersHorizontal },
  { id: "security", title: "安全设置", icon: Shield },
] as const;
type Tab = keyof Options;
const tab = ref<Tab>("display");
const modList = ref<InstanceType<typeof ModList>>();
const root = ref<HTMLElement>();
const alerts = computed(() => [...new Set(errors.value.map(errorText))]);
const dirty = computed(() => unsaved.value?.changes.length ?? 0);
const pending = computed(() => unapplied.value?.changes.length ?? 0);
const status = computed(() => {
  if (dirty.value) return dirty.value + " 项未保存";
  return "设置已保存";
});
const operations = {
  许可: "更新连接设置",
  预检: "刷新状态",
  热键: "设置快捷键",
  暂停: "暂停",
  恢复: "恢复",
  保存: "保存",
  应用: "应用",
  清除: "清除设置",
  急停: "关闭增强",
};
const action = computed(
  () =>
    review.value?.kind === "apply" && review.value.request.actions.length > 0,
);
const firstInvalid = computed(() => {
  if (!invalid.value.length || !page.value) return;
  const [area, id] = invalid.value[0].field.split(".") as [Tab, FeatureId];
  const title =
    [...page.value.mods, ...page.value.enhancements].find((m) => m.id === id)
      ?.title ?? "计数模式";
  return { area, id, title };
});
const issues = computed(() => {
  const result = new Set<Tab>();
  if (!page.value) return result;
  for (const [id, receipt] of Object.entries(
    page.value.session.feedback.receipts,
  )) {
    if (!receipt?.error) continue;
    if (page.value.enhancements.some((e) => e.id === id)) result.add("display");
    else if (page.value.mods.some((m) => m.id === id)) result.add("mods");
    else result.add("security");
  }
  for (const field of [
    ...invalid.value,
    ...errors.value.flatMap((e) => e.fields),
  ])
    result.add(field.field.split(".")[0] as Tab);
  return result;
});
function pickTab(id: Tab) {
  tab.value = id;
  root.value?.closest("main")?.scrollTo(0, 0);
}
function navigate(event: KeyboardEvent) {
  const at = tabs.findIndex((t) => t.id === tab.value);
  const last = tabs.length - 1;
  const next = {
    ArrowLeft: at ? at - 1 : last,
    ArrowRight: at === last ? 0 : at + 1,
    Home: 0,
    End: last,
  }[event.key];
  if (next == null) return;
  event.preventDefault();
  const id = tabs[next].id;
  pickTab(id);
  document.getElementById("ge-tab-" + id)?.focus();
}
async function showInvalid() {
  if (!firstInvalid.value) return;
  const { area, id } = firstInvalid.value;
  pickTab(area);
  if (area === "mods") modList.value?.reveal(id);
  await nextTick();
  const field = root.value?.querySelector<HTMLElement>(
    '[data-feature="' + id + '"]',
  );
  field?.scrollIntoView({ block: "center" });
  const inputs = Array.from(
    field?.querySelectorAll<HTMLInputElement>('input[type="number"]') ?? [],
  );
  const input =
    inputs.find((el) => !el.value || !el.validity.valid) ?? inputs[0];
  input?.focus({ preventScroll: true });
}
</script>

<template>
  <article class="content ge-page wrap" ref="root">
    <header class="bar ge-heading">
      <h1>游戏增强</h1>
      <button class="text" :disabled="!!busy" @click="refresh">
        <RefreshCw :class="{ spin: busy === '预检' }" />刷新状态
      </button>
      <button
        class="ge-stop"
        :disabled="busy === '急停'"
        @click="stop"
        title="立即断开连接，重置修改和安全设置。已执行的操作可能无法撤销。"
      >
        <OctagonX />紧急关闭
      </button>
    </header>
    <div v-if="alerts.length" class="ge-alert ge-error" role="alert">
      <CircleAlert />
      <div>
        <div v-for="message in alerts" :key="message">{{ message }}</div>
      </div>
    </div>
    <p v-if="!page && !errors.length" class="blank" role="status">
      正在读取游戏状态…
    </p>
    <template v-if="page && draft">
      <ConnectionPanel
        :page="page"
        :busy="!!busy"
        :check-directory="failure?.error.code === 'installation_changed'"
        @consent="consent"
        @hotkey="hotkey"
        @pause="pause"
        @settings="emit('settings')"
      />
      <div
        role="tablist"
        aria-label="游戏增强分类"
        class="ge-tabs"
        @keydown="navigate"
      >
        <button
          v-for="item of tabs"
          :key="item.id"
          :id="'ge-tab-' + item.id"
          role="tab"
          :aria-selected="tab === item.id"
          :aria-controls="'ge-' + item.id"
          :tabindex="tab === item.id ? 0 : -1"
          @click="pickTab(item.id)"
        >
          <component :is="item.icon" />{{ item.title }}
          <CircleAlert
            v-if="issues.has(item.id)"
            class="ge-error"
            aria-label="有异常"
          />
          <i
            v-else-if="unsaved?.patch[item.id] || unapplied?.patch[item.id]"
            title="有更改"
          />
        </button>
      </div>
      <fieldset :disabled="!!busy" class="ge-panels">
        <div
          id="ge-display"
          role="tabpanel"
          aria-labelledby="ge-tab-display"
          v-show="tab === 'display'"
        >
          <DisplayPanel v-model="draft" :page="page" :row="row" />
        </div>
        <div
          id="ge-mods"
          role="tabpanel"
          aria-labelledby="ge-tab-mods"
          v-show="tab === 'mods'"
        >
          <ModList
            ref="modList"
            v-model="draft"
            :page="page"
            :row="row"
            :blocked="blocked"
            @execute="apply"
          />
        </div>
        <div
          id="ge-security"
          role="tabpanel"
          aria-labelledby="ge-tab-security"
          v-show="tab === 'security'"
        >
          <SecurityPanel
            v-model="draft"
            :page="page"
            :row="row"
            @clear="review = { kind: 'clear' }"
          />
        </div>
      </fieldset>
      <div class="bar ge-dock">
        <div class="grow" role="status">
          <button
            v-if="firstInvalid"
            class="text ge-error"
            @click="showInvalid"
          >
            <CircleAlert />请检查{{ firstInvalid.title }}<ChevronRight />
          </button>
          <template v-else>
            <b :class="{ 'ge-changed': dirty }">{{ status }}</b>
            <p v-if="busy">正在{{ operations[busy] }}…</p>
            <p v-else-if="failure" class="ge-error">
              {{ errorText(failure.error) }}
            </p>
            <p v-else-if="note">{{ note }}</p>
            <p v-else>
              {{
                blocked || (pending ? pending + " 项待应用" : "与游戏设置一致")
              }}
            </p>
          </template>
        </div>
        <button
          class="text"
          :disabled="!!busy || !dirty"
          @click="reset"
          title="恢复上次保存的设置"
        >
          <RotateCcw />撤销更改
        </button>
        <button
          :disabled="!!busy || !!firstInvalid || !dirty"
          @click="save"
          title="保存到本机，游戏中的设置保持不变"
        >
          <Save />保存
        </button>
        <button
          class="primary"
          :disabled="!!busy || !!blocked || !!firstInvalid || !pending"
          :title="blocked || '应用到当前游戏，保留原来保存的设置'"
          @click="apply()"
        >
          <Check />应用到游戏
        </button>
      </div>
    </template>
    <Modal
      :open="!!review"
      :title="
        review?.kind === 'clear'
          ? '清除安全设置'
          : action
            ? '确认执行'
            : '确认应用'
      "
      @close="review = undefined"
    >
      <template v-if="review?.kind === 'apply'">
        <p class="ge-risk">
          <TriangleAlert />{{
            action
              ? "本次操作可能影响账号和存档，执行后可能无法撤销。其他设置保持不变。"
              : review.request.draft.security
                ? recordWarning
                : "以下更改将应用到当前游戏，可能影响账号和存档。"
          }}
        </p>
        <ul class="ge-review wrap">
          <li v-for="change of review.changes" :key="change.id">
            <b>{{ change.title }}</b>
            <div>{{ change.detail }}</div>
            <small v-if="change.risk">{{ change.risk }}</small>
          </li>
        </ul>
      </template>
      <p v-else>
        将清除本机和游戏中的所有安全设置，包括尚未保存的更改。若已暂停或连接失败，还将取消连接许可。
      </p>
      <div class="bar end">
        <button autofocus @click="review = undefined">取消</button>
        <button class="primary" @click="confirm">
          {{
            review?.kind === "clear"
              ? "确认清除"
              : action
                ? "确认执行"
                : "确认应用"
          }}
        </button>
      </div>
    </Modal>
  </article>
</template>
