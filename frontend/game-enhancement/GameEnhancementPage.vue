<script setup lang="ts">
import { computed, watch } from "vue";
import {
  Pause,
  Play,
  RefreshCw,
  OctagonX,
  TriangleAlert,
  RotateCcw,
  Save,
  Check,
} from "lucide-vue-next";
import Modal from "../Modal.vue";
import FeatureRow from "./FeatureRow.vue";
import ModList from "./ModList.vue";
import SecurityPanel from "./SecurityPanel.vue";
import { errorText, hiddenLabels } from "./options";
import { useEnhancement } from "./useEnhancement";
import "./page.css";

const emit = defineEmits<{ modal: [open: boolean] }>();
const {
  page,
  draft,
  busy,
  review,
  note,
  failure,
  errors,
  active,
  blocked,
  unsaved,
  unapplied,
  invalid,
  responded,
  ignored,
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
const phases = {
  notRunning: "游戏未运行",
  waitingConsent: "等待许可",
  connecting: "连接中",
  connected: "已连接",
  paused: "已暂停",
  stopping: "正在停止",
  stopped: "已停止",
  failed: "会话失败",
};
const environment = computed(() => page.value?.environment);
const session = computed(() => page.value?.session);
const key = computed(() => page.value?.hotkey);
const invalidHint = computed(() =>
  invalid.value.length
    ? "请检查 " + invalid.value.map((f) => f.field).join("、")
    : "",
);
const receiptErrors = computed(() =>
  Object.entries(session.value?.feedback.receipts ?? {})
    .filter(([, r]) => r?.error)
    .map(([id]) => id),
);
function toggle(event: Event, handler: (on: boolean) => void) {
  const input = event.target as HTMLInputElement;
  const on = input.checked;
  input.checked = !on;
  handler(on);
}
function zoom(id: "E03" | "E04", event: Event) {
  if (!draft.value || !page.value) return;
  const display = draft.value.display;
  const on = (event.target as HTMLInputElement).checked;
  if (id === "E03") {
    display.E03 = on;
    if (on) display.E04 = null;
  } else {
    display.E04 = on ? page.value.skillZoomOnPercent : null;
    if (on) display.E03 = false;
  }
}
function jump(id: string) {
  document.getElementById(id)?.scrollIntoView({ block: "start" });
}
</script>
<template>
  <article class="content ge-page wrap">
    <header class="bar">
      <h1>游戏增强</h1>
      <span
        v-if="session"
        class="ge-phase"
        :class="{ 'ge-online': session.phase === 'connected' }"
        ><i />{{ phases[session.phase] }}</span
      >
      <button :disabled="!!busy" @click="refresh">
        <RefreshCw :class="{ spin: busy === '预检' }" />刷新状态
      </button>
      <button class="ge-stop" :disabled="busy === '急停'" @click="stop">
        <OctagonX />紧急关闭
      </button>
    </header>
    <div v-if="errors.length" class="ge-alert ge-error" role="alert">
      <div v-for="(error, i) of errors" :key="i">{{ errorText(error) }}</div>
    </div>
    <p v-if="!page && !errors.length">正在读取游戏增强状态…</p>
    <template v-if="page && draft && environment && session && key">
      <div v-if="page.hints.length" class="ge-alert bar">
        <TriangleAlert />
        <div>
          <p v-for="hint of page.hints" :key="hint">{{ hint }}</p>
        </div>
      </div>
      <section aria-label="环境与许可">
        <div class="ge-row">
          <div class="ge-label">
            <b>游戏目录</b>
            <small
              >{{ environment.gameValid ? "已识别" : "请在设置中检查目录" }}
              {{
                environment.gamePid ? " · PID " + environment.gamePid : ""
              }}</small
            >
            <p>{{ environment.gameDir || "未配置" }}</p>
            <p class="ge-error" v-if="failure?.operation === '许可'">
              {{ errorText(failure.error) }}
            </p>
          </div>
          <label
            >允许连接游戏
            <input
              type="checkbox"
              class="switch"
              role="switch"
              :disabled="!!busy"
              :checked="page.realEnabled"
              @change="toggle($event, consent)"
            />
          </label>
        </div>
        <div class="ge-row">
          <div class="ge-label">
            <b>原生库</b>
            <small>{{
              environment.nativeAvailable
                ? environment.nativeEmbedded
                  ? "内嵌可用"
                  : "可用"
                : "不可用"
            }}</small>
            <p v-if="environment.nativePath">{{ environment.nativePath }}</p>
            <p>
              构建 SHA-256　<span class="mono">{{
                environment.gameAssemblySha256 || "无法读取"
              }}</span>
            </p>
            <p v-if="!environment.loaders.length">暂无加载器检查结果</p>
            <p class="ge-loaders">
              <span v-for="loader of environment.loaders" :key="loader.name"
                >{{ loader.name }} · {{ loader.exists ? "存在" : "不存在" }} /
                {{
                  loader.loaded === null
                    ? "加载未知"
                    : loader.loaded
                      ? "已加载"
                      : "未加载"
                }}</span
              >
            </p>
          </div>
        </div>
        <div class="ge-row">
          <div class="ge-label">
            <b>会话</b>
            <small
              >{{ phases[session.phase] }}
              {{ active ? " · 版本 " + active.generation : "" }}</small
            >
            <p>
              {{
                session.restoreReceived
                  ? "已收到还原回执，请核对停止错误和各项回执。"
                  : "尚未收到还原回执"
              }}
            </p>
            <p v-if="session.error" class="ge-error">
              {{ errorText(session.error) }}
            </p>
            <p
              v-for="(error, i) of session.stopErrors"
              :key="i"
              class="ge-error"
            >
              停止错误 · {{ errorText(error) }}
            </p>
            <p v-if="receiptErrors.length" class="ge-error">
              回执异常 · {{ receiptErrors.join("、") }}
            </p>
          </div>
          <button
            v-if="active"
            :disabled="!!busy"
            @click="pause(session.phase !== 'paused')"
          >
            <Play v-if="session.phase === 'paused'" /><Pause v-else />{{
              session.phase === "paused" ? "恢复会话" : "暂停会话"
            }}
          </button>
        </div>
        <div class="ge-row">
          <div class="ge-label">
            <b>{{ key.combination }}</b>
            <small>全局{{ key.registered ? "已注册" : "未注册" }}</small>
            <p>
              面板快捷键 · 响应 {{ responded }} / 忽略
              {{ ignored }}　全局上次触发 ·
              {{
                key.lastTriggeredAt == null
                  ? "暂无"
                  : new Date(key.lastTriggeredAt).toLocaleString("zh-CN")
              }}
            </p>
            <p v-if="key.reason" class="ge-error">{{ key.reason }}</p>
            <p class="ge-error" v-if="failure?.operation === '热键'">
              {{ errorText(failure.error) }}
            </p>
          </div>
          <label
            >全局急停热键
            <input
              type="checkbox"
              class="switch"
              role="switch"
              :disabled="!!busy"
              :checked="key.enabled"
              @change="toggle($event, hotkey)"
            />
          </label>
        </div>
      </section>

      <div class="bar ge-jumps">
        <button class="text" @click="jump('ge-display')">增强</button>
        <button class="text" @click="jump('ge-mods')">修改</button>
        <button class="text" @click="jump('ge-security')">安全</button>
        <small>行内编辑草稿，保存后仍需应用。重置返回已保存值。</small>
      </div>
      <fieldset :disabled="!!busy" aria-label="草稿">
        <section id="ge-display" aria-labelledby="ge-display-title">
          <h2 id="ge-display-title">增强</h2>
          <FeatureRow
            v-for="item of page.enhancements"
            :key="item.id"
            :id="item.id"
            :title="item.title"
            :hint="item.description"
            :info="row(item.id)"
          >
            <label v-if="item.id === 'E02'">
              <input
                v-model.number="draft.display.E02"
                type="number"
                min="0"
                max="100"
                :aria-label="item.title"
              />%
            </label>
            <template v-else-if="item.id === 'E03' || item.id === 'E04'">
              <small v-if="item.id === 'E03'"
                >锁定与缩放互斥，开启一项会关闭另一项</small
              >
              <label v-if="item.id === 'E04' && draft.display.E04 !== null">
                <input
                  v-model.number="draft.display.E04"
                  type="number"
                  min="0"
                  max="150"
                  aria-label="缩放比例"
                />%
              </label>
              <input
                class="switch"
                type="checkbox"
                role="switch"
                :aria-label="item.title"
                :checked="
                  item.id === 'E03'
                    ? draft.display.E03
                    : draft.display.E04 !== null
                "
                @change="zoom(item.id, $event)"
              />
            </template>
            <template v-else-if="item.id === 'E07'">
              <label v-for="(title, group) of hiddenLabels" :key="group">
                <input type="checkbox" v-model="draft.display.E07[group]" />{{
                  title
                }}
              </label>
            </template>
            <input
              v-else
              class="switch"
              type="checkbox"
              role="switch"
              :aria-label="item.title"
              v-model="draft.display[item.id]"
            />
          </FeatureRow>
        </section>
        <ModList
          v-model="draft"
          :page="page"
          :row="row"
          :blocked="blocked"
          @execute="apply"
        />
        <SecurityPanel
          v-model="draft"
          :page="page"
          :row="row"
          @clear="review = { kind: 'clear' }"
        />
        <p v-if="failure?.operation === '清除'" class="ge-error">
          {{ errorText(failure.error) }}
        </p>
      </fieldset>
      <div class="ge-dock">
        <div class="bar">
          <div class="grow">
            <b>{{
              unsaved?.changes.length
                ? "草稿 · " + unsaved.changes.length + " 项未保存"
                : "草稿已保存"
            }}</b>
            <p>
              {{
                blocked ||
                (unapplied?.changes.length
                  ? "与会话相差 " + unapplied.changes.length + " 项"
                  : "与生效值一致")
              }}
            </p>
          </div>
          <button
            :disabled="!!busy || !unsaved?.changes.length"
            @click="reset"
            title="恢复到已保存值"
          >
            <RotateCcw />重置草稿
          </button>
          <button
            :disabled="!!busy || !!invalidHint || !unsaved?.changes.length"
            @click="save"
          >
            <Save />保存
          </button>
          <button
            class="primary"
            :disabled="
              !!busy || !!blocked || !!invalidHint || !unapplied?.changes.length
            "
            @click="apply()"
          >
            <Check />应用
          </button>
        </div>
        <p v-if="invalidHint" class="ge-error">{{ invalidHint }}</p>
        <p v-if="failure" class="ge-error">
          {{ failure.operation }}失败 · {{ errorText(failure.error) }}
        </p>
        <p v-else-if="busy || note" role="status">
          {{ busy ? "正在" + busy + "…" : note }}
        </p>
      </div>
    </template>
    <Modal
      :open="!!review"
      :title="review?.kind === 'clear' ? '清除安全设置' : '确认应用'"
      @close="review = undefined"
    >
      <template v-if="review?.kind === 'apply'">
        <p>
          {{
            review.request.actions.length
              ? "仅执行本次动作，不应用草稿。动作可能无法撤回。"
              : "请核对本次会话变更。修改可能影响账号和存档。"
          }}
        </p>
        <ul class="ge-review wrap">
          <li v-for="change of review.changes" :key="change.id">
            <b>{{ change.title }} · {{ change.id }}</b>
            <div>{{ change.detail }}</div>
            <small>{{ change.risk }}</small>
          </li>
        </ul>
      </template>
      <p v-else>
        将清除草稿、已保存和会话中的安全设置。会话已暂停或失败时还会撤销连接许可。
      </p>
      <div class="bar end">
        <button autofocus @click="review = undefined">取消</button>
        <button class="primary" @click="confirm">
          {{ review?.kind === "clear" ? "确认清除" : "确认应用" }}
        </button>
      </div>
    </Modal>
  </article>
</template>
