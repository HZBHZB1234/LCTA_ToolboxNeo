<script setup lang="ts">
import {
  computed,
  nextTick,
  ref,
  onActivated,
  onDeactivated,
  onBeforeUnmount,
} from "vue";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowUpRight,
  ChevronRight,
  CircleCheck,
  Cloud,
  Fingerprint,
  FlaskConical,
  Gamepad2,
  Monitor,
  RefreshCw,
  Server,
  ShieldCheck,
  UserRound,
  UserRoundCog,
  Wifi,
  Zap,
  PanelBottom,
  Sun,
  LoaderCircle,
  Unplug,
  LogOut,
  TriangleAlert,
} from "lucide-vue-next";
import Modal from "../Modal.vue";
import GoldenBough from "./GoldenBough.vue";

defineProps<{ dark: boolean }>();
const tabs = ["状态概览", "托管设置", "连接诊断"] as const;
const options = [
  [
    "hosting",
    Cloud,
    "关窗后继续托管",
    "关闭主窗口后保留托盘进程。关闭此项会停止本机值守。",
  ],
  [
    "auto",
    Fingerprint,
    "自动更新登录态",
    "游戏退出满 60 秒后，按原绑定方式更新过期认证。Google 和 Apple 授权失效时需重新确认。",
  ],
  ["minimize", PanelBottom, "最小化到托盘", "最小化工具箱时隐藏任务栏窗口。"],
  ["start", Zap, "开机自动启动", "登录 Windows 时在后台启动 Neo 和镜之种。"],
  ["reduced", Sun, "减少动效", "停止金枝动画，保留静态点阵。"],
] as const;
type Option = (typeof options)[number][0];
type Snapshot = {
  phase: "login" | "register" | "welcome" | "session";
  account: string;
  uid: string | null;
  providers?: string[];
  pendingProvider?: string;
  browser?: { provider: string } | null;
  game: {
    session_status?: string;
    auth_provider?: string;
    can_auto_renew?: boolean;
    last_verified_at?: string;
    has_binding?: boolean;
    automation_paused?: boolean;
    pause_reasons?: string[];
    session_version_outdated?: boolean;
    current_game_version?: string;
    session_game_version?: string;
  };
  connected: boolean;
  compatible: boolean;
  latency: number | null;
  steam: boolean | null;
  running: boolean | null;
  installed: boolean;
  settings: Record<Option, boolean>;
  stale: boolean;
  note: string;
  error: string;
  preview?: boolean;
};
type Dialog =
  | ""
  | "密码登录"
  | "账号管理"
  | "更新游戏认证"
  | "退出登录"
  | "注销账号"
  | "确认注销"
  | "本地预览"
  | "Steam 登录";
const state = ref<Snapshot>(),
  tab = ref<(typeof tabs)[number]>("状态概览"),
  dialog = ref<Dialog>("");
const account = ref(""),
  password = ref(""),
  repeat = ref(""),
  confirm = ref(""),
  error = ref(""),
  feedback = ref(""),
  busy = ref("");
let timer = 0,
  active = false,
  polling = false,
  epoch = 0;
const signed = computed(
  () => state.value?.phase === "session" || state.value?.phase === "welcome",
);
const game = computed(() => state.value?.game);
const providerName = (id?: string) =>
  id === "google"
    ? "Google"
    : id === "apple"
      ? "Apple"
      : id === "steam" || !id
        ? "Steam"
        : "未知方式";
const channel = computed(() =>
  providerName(state.value?.pendingProvider || game.value?.auth_provider),
);
const social = computed(() => signed.value && channel.value !== "Steam");
const canRenewNow = computed(
  () =>
    social.value &&
    game.value?.has_binding &&
    game.value.can_auto_renew &&
    ["EXPIRED", "EXPIRING"].includes(game.value.session_status ?? "") &&
    !game.value.pause_reasons?.includes("ADMIN"),
);
const auth = computed(() => {
  if (!signed.value) return "未登录";
  if (state.value?.stale) return "暂不可用";
  if (!game.value?.has_binding) return "未绑定";
  if (game.value.session_version_outdated) return "版本过旧";
  const names: Record<string, string> = {
    ACTIVE: "有效",
    EXPIRED: "已过期",
    EXPIRING: "即将过期",
    REVOKED: "已撤销",
  };
  return names[game.value.session_status || ""] || "待认证";
});
const checks = computed(() => [
  {
    icon: Gamepad2,
    label: "Steam 客户端",
    result:
      state.value?.steam == null
        ? "未知"
        : state.value.steam
          ? "运行中"
          : "未启动",
  },
  {
    icon: ShieldCheck,
    label: "Steam 组件",
    result: state.value?.installed ? "已找到" : "未找到，请验证游戏完整性",
  },
  {
    icon: Server,
    label: "镜之种服务",
    result: !state.value?.connected
      ? "连接失败"
      : state.value.compatible
        ? "正常 · " + state.value.latency + " ms"
        : "协议不兼容",
  },
  {
    icon: Monitor,
    label: "游戏进程",
    result:
      state.value?.running == null
        ? "未知"
        : state.value.running
          ? "运行中"
          : "已退出",
  },
]);
function resetForm() {
  password.value = "";
  repeat.value = "";
  confirm.value = "";
  account.value = "";
}
function open(name: Dialog) {
  resetForm();
  error.value = "";
  feedback.value = "";
  const switching = name && dialog.value;
  dialog.value = name;
  if (switching) {
    void nextTick(() => {
      const box = document.querySelector<HTMLElement>('.scrim [role="dialog"]');
      (box?.querySelector<HTMLInputElement>("input") ?? box)?.focus();
    });
  }
}
function replace(next: Snapshot) {
  if (
    state.value?.phase !== next.phase ||
    state.value?.account !== next.account
  ) {
    dialog.value = "";
    resetForm();
    tab.value = "状态概览";
  }
  state.value = next;
}
async function poll() {
  if (!active || !state.value || busy.value || polling || document.hidden)
    return;
  const before = epoch;
  polling = true;
  try {
    const result = await invoke<Snapshot>("mirror", {
      request: { action: "state" },
    });
    if (before === epoch && active) replace(result);
  } catch (e) {
    if (before === epoch) error.value = String(e);
  } finally {
    polling = false;
  }
}
async function run(action: string, fields: Record<string, unknown> = {}) {
  if (busy.value) return;
  busy.value = action;
  epoch++;
  error.value = feedback.value = "";
  try {
    const result = await invoke<Snapshot | null>("mirror", {
      request: { action, ...fields },
    });
    if (action === "disconnect") {
      state.value = undefined;
      open("");
      feedback.value = "已断开 Neo，本机登录已保留。";
      return;
    }
    if (!result) return;
    replace(result);
    if (!result.error) {
      if (action !== "preference") open("");
      if (action === "diagnose")
        feedback.value = "检查完成 · " + new Date().toLocaleTimeString();
      if (action === "credentials") feedback.value = "登录凭据已刷新";
      if (action === "delete") feedback.value = "账号已注销";
    }
  } catch (e) {
    error.value = String(e);
  } finally {
    busy.value = "";
    password.value = repeat.value = "";
  }
}
function login(register: boolean) {
  if (register && password.value !== repeat.value) {
    error.value = "两次输入的密码不一致";
    return;
  }
  void run(register ? "register" : "password", {
    account: account.value.trim(),
    password: password.value,
  });
}
function toggle(key: Option, e: Event) {
  const input = e.target as HTMLInputElement;
  const on = input.checked;
  input.checked = !on;
  void run("preference", { key, on });
}
const message = computed(
  () => error.value || state.value?.error || feedback.value,
);
function refresh() {
  return run(state.value ? "refresh" : "init");
}
defineExpose({ refresh });
onActivated(() => {
  active = true;
  if (!state.value && !feedback.value) void run("init");
  else void poll();
  timer = window.setInterval(poll, 4000);
});
function stop() {
  active = false;
  window.clearInterval(timer);
  resetForm();
  dialog.value = "";
}
onDeactivated(stop);
onBeforeUnmount(stop);
</script>
<template>
  <article class="mirror" :class="{ paper: !dark }" :aria-busy="!!busy">
    <div class="cover">
      <div class="composition">
        <GoldenBough v-if="dark" :reduced="state?.settings.reduced" />
        <svg v-else class="watermark" viewBox="0 0 400 400" aria-hidden="true">
          <g fill="none" stroke="currentColor">
            <path
              v-for="i in 15"
              :key="i"
              :transform="`rotate(${i * 3 - 24} 200 200)`"
              d="M200 12 314 200 200 388 86 200Z"
            />
          </g>
        </svg>
        <div class="identity">
          <div class="wordmark">
            <svg
              viewBox="0 0 24 28"
              fill="none"
              stroke="currentColor"
              stroke-width="1.6"
              aria-hidden="true"
            >
              <path
                d="M12 1 22 14 12 27 2 14Z M12 1V27 M2 14 12 18 22 14 12 10Z"
              />
            </svg>
            SEED OF MIRROR
          </div>
          <h1>镜之种</h1>
          <div class="mirror-account">
            <UserRound /><b class="trim" :title="state?.account">{{
              state?.account ||
              (signed
                ? "已登录"
                : state?.phase === "register"
                  ? "待注册"
                  : state
                    ? "未登录"
                    : busy
                      ? "正在连接"
                      : "未连接")
            }}</b
            ><span v-if="state?.uid">UID {{ state.uid }}</span>
          </div>
          <div class="mirror-actions">
            <button
              v-if="state?.browser"
              :disabled="!!busy"
              @click="run('cancel')"
            >
              取消授权
            </button>
            <template v-else-if="signed">
              <a
                v-if="state?.preview"
                href="https://som.lcta.top/"
                target="_blank"
                rel="noopener noreferrer"
                >网页工作台<ArrowUpRight
              /></a>
              <button
                v-else
                class="primary"
                :disabled="!!busy"
                @click="run('workbench')"
              >
                网页工作台<ArrowUpRight />
              </button>
              <button :disabled="!!busy" @click="open('账号管理')">
                <UserRoundCog />账号管理
              </button>
            </template>
            <button
              v-else-if="!state"
              class="primary"
              :disabled="!!busy"
              @click="refresh"
            >
              <RefreshCw />{{ busy ? "连接中" : "连接镜之种" }}
            </button>
            <button
              v-else-if="state.phase === 'register'"
              :disabled="!!busy"
              @click="run('cancel')"
            >
              取消注册
            </button>
            <template v-else>
              <button
                class="primary"
                :disabled="!!busy"
                @click="open('Steam 登录')"
              >
                <Gamepad2 /> Steam 登录
              </button>
              <button
                v-for="id in ['google', 'apple']"
                :key="id"
                :disabled="!!busy || !state.providers?.includes(id)"
                :title="
                  state.providers?.includes(id)
                    ? '在系统浏览器中授权'
                    : '当前服务暂未开放此方式'
                "
                @click="run('browser', { provider: id })"
              >
                {{ providerName(id) }} 登录
              </button>
              <button :disabled="!!busy" @click="open('密码登录')">
                密码登录
              </button>
            </template>
          </div>
        </div>
      </div>
    </div>
    <div class="console">
      <div class="views">
        <button
          v-for="name in tabs"
          :key="name"
          :aria-pressed="tab === name"
          :disabled="!state"
          @click="
            tab = name;
            feedback = '';
          "
        >
          {{ name }}
        </button>
        <button
          v-if="state?.preview"
          class="preview-mode"
          @click="open('本地预览')"
        >
          <FlaskConical />本地预览
        </button>
        <button
          v-else-if="state"
          class="preview-mode"
          :disabled="!!busy"
          @click="refresh"
        >
          <RefreshCw />刷新状态
        </button>
      </div>
      <div
        v-if="state?.browser"
        role="status"
        class="mirror-info browser-confirm"
      >
        <LoaderCircle class="spin" />
        <span
          >请在系统浏览器中完成
          {{ providerName(state.browser.provider) }} 授权并返回此页面</span
        >
      </div>
      <p v-else-if="busy && !dialog" class="mirror-info" role="status">
        <LoaderCircle class="spin" />
        {{
          busy === "steam" || (busy === "reauth" && !social)
            ? "正在通过 Steam 验证，请勿启动游戏…"
            : "正在同步镜之种… "
        }}
      </p>
      <p v-else-if="message && !dialog" role="status" class="mirror-info">
        {{ message }}
      </p>
      <template v-if="state && !state.browser">
        <div
          v-if="
            tab === '托管设置' ||
            (tab === '状态概览' && state.phase === 'welcome')
          "
          class="entries"
        >
          <div v-if="state.phase === 'welcome'" class="entry">
            <b class="grow">欢迎使用镜之种，请确认托管偏好</b
            ><button class="primary" :disabled="!!busy" @click="run('finish')">
              完成设置
            </button>
          </div>
          <label
            v-for="[key, icon, title, hint] in options"
            :key="key"
            class="entry"
          >
            <span class="symbol"><component :is="icon" /></span
            ><span class="grow"
              ><b>{{ title }}</b
              ><span class="hint">{{ hint }}</span></span
            >
            <input
              class="switch"
              type="checkbox"
              role="switch"
              :aria-label="title"
              :checked="state.settings[key]"
              :disabled="!!busy"
              @change="toggle(key, $event)"
            />
          </label>
        </div>
        <div v-else-if="tab === '连接诊断'" class="entries diagnostics">
          <div class="entry" v-for="item in checks" :key="item.label">
            <div class="symbol"><component :is="item.icon" /></div>
            <b class="grow">{{ item.label }}</b>
            <div class="indicator">{{ item.result }}</div>
          </div>
          <div class="test">
            <small>只检查本机进程、组件和服务能力，不会登录游戏。</small
            ><button :disabled="!!busy" @click="run('diagnose')">
              <RefreshCw />重新检查
            </button>
          </div>
        </div>
        <form
          v-else-if="state.phase === 'register'"
          class="mirror-form"
          @submit.prevent="login(true)"
        >
          <h2>创建镜之种账号</h2>
          <p>
            已通过 {{ channel }} 验证。每个 UID 只能绑定一种方式。账号限 3–64
            位字母、数字、点、下划线或连字符。
          </p>
          <div class="bar">
            <input
              v-model="account"
              aria-label="账号"
              required
              minlength="3"
              maxlength="64"
              placeholder="账号"
              autocomplete="off"
            />
            <input
              v-model="password"
              aria-label="密码"
              required
              type="password"
              minlength="8"
              placeholder="密码（至少 8 位）"
              autocomplete="new-password"
            />
            <input
              v-model="repeat"
              aria-label="确认密码"
              required
              type="password"
              placeholder="确认密码"
              autocomplete="new-password"
            />
            <button class="primary" :disabled="!!busy">注册并绑定</button>
          </div>
        </form>
        <div v-else class="entries">
          <div class="entry">
            <div class="symbol"><ShieldCheck /></div>
            <div class="grow">
              <b
                >游戏认证<span v-if="signed"> · {{ channel }}</span></b
              >
              <p v-if="social">
                {{
                  canRenewNow && game?.automation_paused
                    ? "可以直接续期，手动暂停的任务会保持暂停"
                    : game?.can_auto_renew
                      ? game.automation_paused
                        ? "已暂停，恢复自动化后可自动续期"
                        : "认证过期后由服务端自动续期"
                      : game?.session_status === "ACTIVE"
                        ? "认证过期后请用原账号重新授权"
                        : "请用原绑定账号重新授权"
                }}
              </p>
              <p>
                {{
                  !signed
                    ? "首次使用请退出游戏，选择一种方式验证。每个 UID 只能绑定一种方式。"
                    : state.stale
                      ? "暂时无法确认游戏状态，请刷新重试"
                      : game?.session_version_outdated
                        ? "游戏版本已更新，请重新认证"
                        : game?.last_verified_at
                          ? "最近验证 · " +
                            new Date(game.last_verified_at).toLocaleString()
                          : "请退出游戏后更新认证"
                }}
              </p>
            </div>
            <div class="indicator">
              <CircleCheck v-if="auth === '有效'" />{{ auth }}
            </div>
            <button
              v-if="signed"
              :disabled="!!busy"
              @click="open('更新游戏认证')"
            >
              <RefreshCw />更新认证
            </button>
            <button v-else :disabled="!!busy" @click="open('Steam 登录')">
              开始验证
            </button>
          </div>
          <div class="entry">
            <div class="symbol"><Cloud /></div>
            <div class="grow">
              <b>后台托管</b>
              <p>
                {{
                  !signed
                    ? "登录后可在后台维护游戏认证"
                    : !state.settings.hosting
                      ? "已停止本机托管"
                      : state.note ||
                        (game?.automation_paused
                          ? "服务端已暂停 · " +
                            (game.pause_reasons?.join(" / ") || "请查看工作台")
                          : "关闭窗口后继续运行")
                }}
              </p>
            </div>
            <div class="indicator">
              <span v-if="signed && state.settings.hosting" class="signal"
                ><span v-for="n in 5" :key="n"></span></span
              >{{ signed && state.settings.hosting ? "值守中" : "未开启" }}
            </div>
            <label class="toggle"
              ><input
                type="checkbox"
                class="switch"
                role="switch"
                aria-label="后台托管"
                :checked="signed && state.settings.hosting"
                :disabled="!!busy || !signed"
                @change="toggle('hosting', $event)"
            /></label>
          </div>
          <div class="entry">
            <div class="symbol"><Wifi /></div>
            <div class="grow">
              <b>服务连接</b>
              <p>mirror.lcta.top</p>
            </div>
            <div class="indicator">
              <CircleCheck v-if="state.connected && state.compatible" />{{
                !state.connected
                  ? "连接失败"
                  : state.compatible
                    ? "正常"
                    : "不兼容"
              }}
            </div>
            <button class="diagnose" @click="tab = '连接诊断'">
              查看诊断<ChevronRight />
            </button>
          </div>
        </div>
        <button
          v-if="!signed"
          class="text"
          :disabled="!!busy"
          @click="run('disconnect')"
        >
          <Unplug />断开 Neo，释放独立客户端
        </button>
      </template>
    </div>
    <Modal :open="!!dialog" :title="dialog" :locked="!!busy" @close="open('')">
      <p v-if="message" role="alert" class="mirror-info">{{ message }}</p>
      <p v-if="busy" class="mirror-info">
        <LoaderCircle class="spin" />正在处理，请稍候…
      </p>
      <form
        v-if="dialog === '密码登录'"
        class="mirror-login"
        @submit.prevent="login(false)"
      >
        <p>使用镜之种账号登录。请勿输入 Steam、Google 或 Apple 密码。</p>
        <input
          v-model="account"
          required
          maxlength="64"
          aria-label="镜之种账号"
          placeholder="镜之种账号"
          autocomplete="off"
          autofocus
        />
        <input
          v-model="password"
          required
          type="password"
          aria-label="镜之种密码"
          placeholder="镜之种密码"
          autocomplete="off"
        />
        <button class="primary" :disabled="!!busy">登录</button>
      </form>
      <template v-if="dialog === 'Steam 登录' || dialog === '更新游戏认证'">
        <p v-if="canRenewNow">
          使用现有
          {{
            channel
          }}
          授权续期游戏认证，无需再次登录。授权失效后，请用原账号重新授权。
        </p>
        <p v-else-if="social">
          请在系统浏览器中使用原 {{ channel }} 账号授权。镜之种会核对游戏
          UID，不能切换绑定方式。
        </p>
        <p v-else>
          请先登录 Steam
          并退出游戏。验证会短暂显示游戏运行中。使用自动化可能违反游戏条款。
        </p>
        <p v-if="state?.running">
          <TriangleAlert /> 当前游戏正在运行，重新认证会让游戏掉线。
        </p>
        <div class="bar end">
          <button :disabled="!!busy" @click="open('')">取消</button>
          <button
            class="primary"
            :disabled="!!busy"
            @click="
              dialog === 'Steam 登录'
                ? run('steam')
                : run('reauth', { interrupt: state?.running === true })
            "
          >
            {{
              state?.running && signed
                ? "仍要更新并中断游戏"
                : canRenewNow
                  ? "立即续期"
                  : social
                    ? "在浏览器中授权"
                    : "使用 Steam 验证"
            }}
          </button>
        </div>
      </template>
      <template v-if="dialog === '账号管理'">
        <p>
          {{ state?.account }} · {{ state?.uid || "未绑定" }}<br />Neo
          和独立客户端共用本机登录，一次只能运行一方。
        </p>
        <button
          class="account-choice"
          :disabled="!!busy"
          @click="run('credentials')"
        >
          <RefreshCw />刷新凭据
        </button>
        <button
          class="account-choice"
          :disabled="!!busy"
          @click="run('disconnect')"
        >
          <Unplug />断开 Neo，保留登录
        </button>
        <button
          class="account-choice"
          :disabled="!!busy"
          @click="open('退出登录')"
        >
          <LogOut />退出登录
        </button>
        <button
          class="text"
          :disabled="!!busy || !state?.account"
          @click="open('注销账号')"
        >
          注销账号
        </button>
      </template>
      <template v-if="dialog === '退出登录'">
        <p>将清除 Neo 和独立客户端共用的本机登录信息。其他设备不受影响。</p>
        <button class="primary" :disabled="!!busy" @click="run('logout')">
          确认退出登录
        </button>
      </template>
      <template v-if="dialog === '注销账号'">
        <p>
          注销会停用账号并清除游戏授权。原 UID
          可重新注册，服务端保留必要的安全记录。只想切换客户端时请选择「断开
          Neo」。
        </p>
        <button @click="open('确认注销')">继续注销</button>
      </template>
      <template v-if="dialog === '确认注销'">
        <p>请输入当前镜之种账号名 {{ state?.account }} 确认永久注销。</p>
        <div class="bar">
          <input
            v-model="confirm"
            aria-label="确认注销账号名"
            autocomplete="off"
          /><button
            :disabled="!!busy || !confirm || confirm !== state?.account"
            @click="run('delete', { account: confirm, confirm: true })"
          >
            永久注销
          </button>
        </div>
      </template>
      <p v-if="dialog === '本地预览'">
        浏览器只使用示例数据。请在桌面版中连接真实账号，不要在预览里输入真实密码。
      </p>
    </Modal>
  </article>
</template>
<style scoped src="./mirror.css"></style>
