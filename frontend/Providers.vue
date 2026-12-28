<script setup lang="ts">
import { ref, computed, watch, nextTick, onBeforeUnmount } from "vue";
import {
  Plus,
  SlidersHorizontal,
  ChevronDown,
  X,
  Check,
  ArrowUpRight,
  Search,
  RefreshCcw,
  Star,
  Eye,
  EyeOff,
  Trash2,
  ArrowLeft,
  LoaderCircle,
  CheckCircle2,
  CircleAlert,
  FlaskConical,
  Activity,
  Pencil,
  Plug,
  ArrowRight,
} from "lucide-vue-next";
import {
  request,
  type Status,
  type Profile,
  type Preset,
  type Model,
  type Price,
} from "./bridge";
const props = defineProps<{
  status: Status;
  busy: boolean;
  compact?: boolean;
  refresh: () => Promise<void>;
}>();
const emit = defineEmits<{
  lock: [v: boolean];
  modal: [v: boolean];
  notify: [msg: string, bad?: boolean];
  settings: [];
}>();
type Result = {
  models?: Model[];
  updated?: number;
  cn?: string;
  source?: string;
  issues?: string[];
  first?: number;
  ms?: number;
  latency?: number;
  cost?: number | null;
  input?: number;
  output?: number;
  currency?: string;
  allowance?: number;
};
type Panel =
  | "library"
  | "edit"
  | "model"
  | "delete"
  | "test"
  | "result"
  | "usage"
  | "";
const accounts = computed(() => props.status.services?.accounts || []);
const active = computed(() =>
  accounts.value.find((p) => p.id === props.status.services?.active),
);
const presets = computed(() => props.status.services?.catalog || []);
const entry = (kind: string) => presets.value.find((v) => v.id === kind);
const panel = ref<Panel>(""),
  draft = ref<Profile>(),
  secret = ref(""),
  reveal = ref(false),
  clear = ref(false),
  query = ref(""),
  category = ref("全部"),
  tab = ref("可对话"),
  loading = ref(""),
  hint = ref(""),
  problem = ref(""),
  test = ref<Result>(),
  editing = ref(false),
  box = ref<HTMLElement>(),
  input = ref<HTMLInputElement>();
const maxRequests = computed(() =>
  draft.value?.kind === "go"
    ? 20
    : draft.value?.kind === "deepseek"
      ? 2000
      : 4096,
);
const backups = computed(() =>
  (props.status.services?.backups || [])
    .map((id) => accounts.value.find((a) => a.id === id))
    .filter((a): a is Profile => !!a),
);
const candidates = computed(() =>
  accounts.value.filter(
    (a) => a.id !== active.value?.id && a.model && !backups.value.includes(a),
  ),
);
const enabled = computed(() => !!props.status.services?.fallback);
function priority(ids: string[], value = enabled.value) {
  return invoke("fallback", { enabled: value, backups: ids }, true);
}
function moveBackup(index: number, step: number) {
  const ids = backups.value.map((p) => p.id);
  if (!step) ids.splice(index, 1);
  else ids.splice(index + step, 0, ...ids.splice(index, 1));
  return priority(ids);
}
const builtin = computed(() => entry(draft.value?.kind || ""));
const previous = computed(() =>
  accounts.value.find((p) => p.id === draft.value?.id),
);
const sameAddress = computed(
  () =>
    !!previous.value &&
    previous.value.endpoint === draft.value?.endpoint &&
    previous.value.protocol === draft.value?.protocol &&
    previous.value.workspace === draft.value?.workspace,
);
const savedKey = computed(
  () => !!previous.value?.hasKey && sameAddress.value && !clear.value,
);

const modelInfo = computed(() =>
  draft.value?.models.find((m) => m.id === draft.value?.model),
);
const unavailable = computed(
  () => draft.value?.updated && draft.value.model && !modelInfo.value,
);
const money = (price?: Price | null) =>
  price
    ? price.currency === "quota"
      ? "订阅额度"
      : price.currency +
        " " +
        price.input +
        " / " +
        price.output +
        " · 每百万 Token"
    : "价格未提供";
const supported = (v: boolean | null | undefined) =>
  v == null ? "未知" : v ? "支持" : "不支持";
const currentPrice = computed(() => {
  const p = draft.value;
  if (!p?.model || !Object.hasOwn(p.prices, p.model)) return;
  return p.prices[p.model];
});
function priceToggle() {
  const p = draft.value!;
  if (!p.model) return;
  if (currentPrice.value) delete p.prices[p.model];
  else
    p.prices = {
      ...p.prices,
      [p.model]: {
        ...(modelInfo.value?.price || {
          currency: builtin.value?.currency || "USD",
          input: 0,
          output: 0,
        }),
      },
    };
}
const filtered = computed(() =>
  presets.value.filter(
    (p) =>
      (category.value === "全部" || category.value === p.category) &&
      [p.name, p.search, p.id]
        .join(" ")
        .toLowerCase()
        .includes(query.value.toLowerCase().trim()),
  ),
);
const list = computed(() => {
  const p = draft.value;
  if (!p) return [];
  const all = new Map(p.models.map((m) => [m.id, m]));
  for (const id of [p.model, ...p.favorites, ...p.recent])
    if (id && !all.has(id)) all.set(id, { id, name: id, other: false });
  let entries = [...all.values()];
  if (tab.value === "可对话") entries = entries.filter((m) => !m.other);
  if (tab.value === "收藏")
    entries = entries.filter((m) => p.favorites.includes(m.id));
  if (tab.value === "最近")
    entries = p.recent.map((id) => all.get(id)!).filter(Boolean);
  const search = query.value.trim().toLowerCase();
  if (search)
    entries = entries.filter((m) =>
      (m.name + " " + m.id).toLowerCase().includes(search),
    );
  if (tab.value !== "最近")
    entries.sort(
      (x, y) =>
        Number(p.favorites.includes(y.id)) - Number(p.favorites.includes(x.id)),
    );
  return entries;
});
const limit = ref(80);
watch([query, tab], () => (limit.value = 80));
const usage = computed(
  () =>
    props.status.byAccount?.filter((v) => v.provider === draft.value?.id) ?? [],
);
const clone = (p: Profile): Profile => JSON.parse(JSON.stringify(p));
const title = computed(
  () =>
    ({
      library: "添加内置供应商",
      edit: draft.value?.id
        ? "编辑供应商"
        : builtin.value?.name || "添加自定义供应商",
      model: "选择模型",
      delete: "删除供应商",
      test: "测试翻译",
      result: "测试结果",
      usage: "用量统计",
      "": "",
    })[panel.value],
);
let timer = 0;
const cancelTimer = () => window.clearTimeout(timer);
function open(page: Panel) {
  cancelTimer();
  hint.value = "";
  problem.value = "";
  query.value = "";
  panel.value = page;
  if (page === "library") category.value = "全部";
  if (page === "model") tab.value = "可对话";
  emit("modal", !!page);
  nextTick(() => {
    if (box.value) box.value.scrollTop = 0;
    (input.value || box.value)?.focus();
  });
}
function close() {
  if (loading.value) return;
  if (panel.value === "model" && editing.value) {
    open("edit");
    return;
  }
  secret.value = "";
  reveal.value = false;
  clear.value = false;
  draft.value = undefined;
  test.value = undefined;
  editing.value = false;
  open("");
}
function start(p?: Profile, b?: Preset) {
  editing.value = true;
  secret.value = "";
  reveal.value = false;
  clear.value = false;
  let duplicate = 0;
  while (
    b &&
    accounts.value.some(
      (v) => v.name === b.name + (duplicate ? " " + (duplicate + 1) : ""),
    )
  )
    duplicate++;
  draft.value = p
    ? clone(p)
    : {
        id: "",
        kind: b?.id || "custom",
        name: b ? b.name + (duplicate ? " " + (duplicate + 1) : "") : "",
        protocol: b?.protocol || "openai",
        endpoint: b?.endpoint || "",
        workspace: "",
        model: "",
        models: [],
        updated: 0,
        concurrency: 6,
        rpm: 0,
        tpm: 0,
        timeout: 90,
        prices: {},
        reasoning: "auto",
        favorites: [],
        recent: [],
      };
  open("edit");
}
function inspect(p: Profile, page: Panel) {
  editing.value = false;
  draft.value = clone(p);
  open(page);
}
function resetBinding() {
  if (!draft.value) return;
  const wasBound = !!(previous.value || secret.value || draft.value.updated);
  cancelTimer();
  secret.value = "";
  clear.value = true;
  reveal.value = false;
  draft.value.models = [];
  draft.value.updated = 0;
  draft.value.recent = [];
  draft.value.favorites = [];
  draft.value.prices = {};
  hint.value = wasBound ? "服务地址或认证范围已变化，请重新填写密钥。" : "";
}
async function invoke(
  op: string,
  args: Record<string, unknown> = {},
  refresh = false,
) {
  cancelTimer();
  if (loading.value || props.busy) return;
  loading.value = op;
  emit("lock", true);
  problem.value = "";
  hint.value = "";
  try {
    const data = await request<Result>("provider", { op, ...args });
    if (refresh) await props.refresh();
    return data;
  } catch (e) {
    if (panel.value) problem.value = String(e);
    else emit("notify", String(e), true);
  } finally {
    loading.value = "";
    emit("lock", false);
  }
}
function auto() {
  cancelTimer();
  if (!secret.value.trim() || !draft.value?.endpoint || panel.value !== "edit")
    return;
  timer = window.setTimeout(() => {
    if (panel.value === "edit") discover();
  }, 1050);
}
function payload() {
  const p = draft.value!;
  return {
    profile: p,
    secret: secret.value.trim(),
    clear: clear.value,
    activate: !active.value,
  };
}
async function discover(check = false) {
  const p = draft.value!;
  if (
    !p.endpoint ||
    (p.kind !== "custom" && !secret.value.trim() && !savedKey.value)
  ) {
    problem.value = "请先填写地址和密钥";
    return false;
  }
  const res = await invoke("probe", payload());
  if (!res) return false;
  p.models = res.models || [];
  p.updated = res.updated || 0;
  hint.value = p.models.length
    ? "目录可访问 · 获取到 " +
      p.models.length +
      " 个模型。账号权限以实际调用为准。"
    : "接口可访问，但没有返回模型。可以手动填写 ID。";
  if (check) {
    const time = res.latency == null ? "" : res.latency + " ms · ";
    const status = !p.model
      ? "未选择模型"
      : p.models.some((m) => m.id === p.model)
        ? "目录包含当前模型"
        : "目录未列出当前 ID，可手动保存";
    hint.value = time + status + "。未执行推理，公开目录无法证明密钥有效。";
  }
  return true;
}
async function store(probe = false) {
  const p = draft.value!;
  if (
    !Number.isInteger(p.concurrency) ||
    p.concurrency < 1 ||
    p.concurrency > maxRequests.value ||
    !Number.isInteger(p.timeout) ||
    p.timeout < 10 ||
    p.timeout > 600 ||
    ![p.rpm, p.tpm].every((v) => Number.isSafeInteger(v) && v >= 0)
  ) {
    problem.value =
      "并发应为 1–" +
      maxRequests.value +
      "，超时应为 10–600 秒，限流应为非负整数";
    return;
  }
  if (!p.name.trim() || !p.endpoint.trim() || !p.model.trim()) {
    problem.value = "请填写显示名称、地址和模型 ID";
    return;
  }
  if (p.kind !== "custom" && !secret.value.trim() && !savedKey.value) {
    problem.value = "请填写 API Key";
    return;
  }
  if (probe && !(await discover())) return;
  await nextTick();
  const res = await invoke("save", payload(), true);
  if (res) {
    close();
    emit("notify", "供应商已保存");
  }
}
async function update(p: Profile) {
  const res = await invoke("refresh", { id: p.id }, true);
  if (!res) return;
  if (draft.value?.id === p.id) {
    draft.value.models = res.models || [];
    draft.value.updated = res.updated || 0;
    hint.value = "模型列表已刷新";
  } else
    emit(
      "notify",
      "已获取 " + (res.models?.length || 0) + " 个模型，保留当前选择",
    );
}
async function activate(p: Profile, model = p.model) {
  if (!model.trim()) {
    start(p);
    return;
  }
  const res = await invoke("activate", { id: p.id, model: model.trim() }, true);
  if (res) {
    close();
    emit("notify", "当前模型 · " + p.name + " / " + model);
  }
}
function choose(model: string) {
  if (!draft.value || !model.trim()) return;
  if (editing.value) {
    draft.value.model = model.trim();
    open("edit");
  } else activate(draft.value, model);
}
async function favorite(id: string) {
  const p = draft.value!;
  if (
    !editing.value &&
    !(await invoke("favorite", { id: p.id, model: id }, true))
  )
    return;
  if (p.favorites.includes(id))
    p.favorites = p.favorites.filter((m) => m !== id);
  else p.favorites.push(id);
}
async function remove() {
  if (await invoke("delete", { id: draft.value!.id }, true)) {
    close();
    emit("notify", "已删除该供应商和本机密钥");
  }
}
async function translate() {
  const res = await invoke(
    "test",
    { id: draft.value!.id, confirmed: true },
    true,
  );
  if (res) {
    test.value = res;
    open("result");
  }
}
function activateFromSelect(event: Event) {
  const el = event.target as HTMLSelectElement;
  const p = accounts.value.find((v) => v.id === el.value);
  el.value = active.value?.id || "";
  if (p) activate(p);
}
function capture(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    close();
  }
  if (e.key !== "Tab" || !box.value) return;
  const nodes = [
    ...box.value.querySelectorAll<HTMLElement>(
      "button:not([disabled]),input:not([disabled]),select:not([disabled]),summary",
    ),
  ].filter((n) => n.getClientRects().length);
  if (!nodes.length) return;
  if (e.shiftKey && document.activeElement === nodes[0]) {
    e.preventDefault();
    nodes.at(-1)?.focus();
  } else if (!e.shiftKey && document.activeElement === nodes.at(-1)) {
    e.preventDefault();
    nodes[0].focus();
  }
}
onBeforeUnmount(() => {
  cancelTimer();
  emit("modal", false);
});
</script>
<template>
  <section v-if="compact" class="bar service-strip">
    <template v-if="accounts.length">
      <select
        aria-label="当前供应商"
        :disabled="busy"
        :value="active?.id || ''"
        @change="activateFromSelect"
      >
        <option value="" disabled>选择供应商</option>
        <option v-for="p of accounts" :key="p.id" :value="p.id">
          {{ p.name }}
        </option>
      </select>
      <button
        class="model-switch"
        :disabled="busy || !active"
        @click="active && inspect(active, 'model')"
      >
        <span class="trim">{{ active?.model || "选择模型" }}</span
        ><ChevronDown />
      </button>
      <button
        title="刷新模型列表"
        aria-label="刷新模型列表"
        :disabled="busy || !active"
        @click="active && update(active)"
      >
        <RefreshCcw :class="{ spin: loading === 'refresh' }" />
      </button>
    </template>
    <template v-else
      ><p class="grow">离线处理可直接使用。联网翻译前请添加模型服务。</p>
      <button @click="emit('settings')"><Plus />添加供应商</button></template
    >
  </section>
  <section v-else id="services">
    <h2>
      模型服务
      <small>{{
        accounts.length
          ? accounts.length + " 个账号 · 更改即时生效"
          : "添加后即可在工作台选择模型"
      }}</small>
    </h2>
    <div class="bar provider-actions">
      <button class="primary" :disabled="busy" @click="open('library')">
        <Plus />添加内置供应商
      </button>
      <button :disabled="busy" @click="start()">
        <Plus />添加自定义供应商
      </button>
    </div>
    <section v-if="accounts.length" class="card rows">
      <article v-for="p of accounts" :key="p.id" class="account">
        <div class="bar">
          <button
            :aria-pressed="p.id === active?.id"
            :disabled="busy"
            :title="p.id === active?.id ? '当前使用' : '切换到此供应商'"
            class="account-select text"
            @click="activate(p)"
          >
            <span class="choice"><Check v-if="p.id === active?.id" /></span
            ><b class="trim">{{ p.name }}</b>
          </button>
          <span v-if="p.id === active?.id" class="pill">当前使用</span>
          <span class="grow"></span>
          <button class="text" :disabled="busy" @click="start(p)">
            <Pencil />编辑
          </button>
          <button
            class="text"
            :disabled="busy"
            :aria-label="'删除 ' + p.name"
            title="删除供应商"
            @click="inspect(p, 'delete')"
          >
            <Trash2 />
          </button>
        </div>
        <div class="profile-body">
          <button
            class="model-switch"
            :disabled="busy"
            @click="inspect(p, 'model')"
          >
            <span class="trim">{{ p.model || "选择模型" }}</span
            ><ChevronDown />
          </button>
          <small
            >{{ entry(p.kind)?.name || "自定义" }} · 并发 {{ p.concurrency }} ·
            {{
              p.updated
                ? "上次获取 " + new Date(p.updated).toLocaleDateString("zh-CN")
                : "未获取列表"
            }}</small
          >
          <p
            v-if="
              p.updated && p.model && !p.models.some((m) => m.id === p.model)
            "
          >
            当前 ID 未在目录中找到，已保留手动选择。
          </p>
          <div class="bar account-tools">
            <button class="text" :disabled="busy" @click="update(p)">
              <RefreshCcw />刷新模型
            </button>
            <button class="text" :disabled="busy" @click="inspect(p, 'test')">
              <FlaskConical />测试翻译
            </button>
            <button class="text" :disabled="busy" @click="inspect(p, 'usage')">
              <Activity />用量统计
            </button>
          </div>
        </div>
      </article>
    </section>
    <section class="card rows route-panel" v-if="accounts.length > 1">
      <div class="bar">
        <b class="grow">自动回退</b>
        <input
          type="checkbox"
          class="switch"
          aria-label="自动回退"
          :checked="enabled"
          :disabled="busy"
          @change="
            priority(
              backups.map((p) => p.id),
              !enabled,
            )
          "
        />
      </div>
      <template v-if="enabled">
        <p class="wrap">
          主模型 · {{ active?.name || "请选择当前账号" }}
          {{
            active?.model
          }}。故障时按以下顺序使用各账号所选模型，当前账号会自动跳过。
        </p>
        <div v-for="(p, i) in backups" :key="p.id" class="bar">
          <span class="trim grow"
            >{{ i + 1 }}. {{ p.name }} / {{ p.model }} · 并发
            {{ p.concurrency }}
            {{ p.id === active?.id ? "（跳过）" : "" }}</span
          >
          <button :disabled="busy || i === 0" @click="moveBackup(i, -1)">
            上移
          </button>
          <button
            :disabled="busy || i === backups.length - 1"
            @click="moveBackup(i, 1)"
          >
            下移
          </button>
          <button :disabled="busy" @click="moveBackup(i, 0)">移除</button>
        </div>
        <select
          v-if="candidates.length"
          :disabled="busy"
          aria-label="添加备用模型"
          value=""
          @change="
            priority([
              ...backups.map((p) => p.id),
              ($event.target as HTMLSelectElement).value,
            ])
          "
        >
          <option value="" disabled>＋ 添加备用模型</option>
          <option v-for="p in candidates" :key="p.id" :value="p.id">
            {{ p.name }} / {{ p.model }}
          </option>
        </select>
        <p v-if="!backups.some((p) => p.id !== active?.id)">
          尚未选择可用的备用账号。
        </p>
      </template>
    </section>
    <p v-if="loading && !panel">
      <LoaderCircle class="spin" /> 正在访问供应商…
    </p>
  </section>
  <Teleport to="body">
    <div
      v-if="panel"
      class="scrim service-overlay"
      @mousedown.self="close"
      @keydown="capture"
    >
      <section
        class="card service-dialog"
        role="dialog"
        aria-modal="true"
        :aria-label="title"
        tabindex="-1"
        ref="box"
      >
        <div class="bar service-top">
          <button
            v-if="panel === 'model' && editing"
            class="text"
            title="返回"
            @click="close"
          >
            <ArrowLeft />
          </button>
          <h3 class="grow">{{ title }}</h3>
          <button
            aria-label="关闭"
            class="text"
            :disabled="!!loading"
            @click="close"
          >
            <X />
          </button>
        </div>
        <div
          v-if="panel === 'library' || panel === 'model'"
          class="service-find"
        >
          <div class="bar">
            <Search /><input
              ref="input"
              v-model="query"
              :placeholder="
                panel === 'library' ? '搜索名称或品牌' : '搜索名称或输入模型 ID'
              "
              @keydown.enter.prevent="
                panel === 'model' && query.trim() ? choose(query) : undefined
              "
            />
          </div>
          <div v-if="panel === 'library'" class="bar filters">
            <button
              v-for="name of ['全部', '国内官方', '聚合服务', '国际官方']"
              :aria-pressed="category === name"
              @click="category = name"
            >
              {{ name }}
            </button>
          </div>
          <div v-else class="bar filters">
            <button
              v-for="name of ['可对话', '收藏', '最近', '全部']"
              :aria-pressed="tab === name"
              @click="tab = name"
            >
              {{ name }}
            </button>
            <div class="grow"></div>
            <button
              title="刷新模型"
              :disabled="!!loading"
              @click="editing ? discover() : update(draft!)"
            >
              <RefreshCcw :class="{ spin: !!loading }" />
            </button>
          </div>
        </div>
        <div v-if="panel === 'library'" class="service-grid">
          <button
            v-for="item of filtered"
            :key="item.id"
            @click="start(undefined, item)"
          >
            <span class="mark">{{ item.name[0] }}</span
            ><span class="grow"
              ><b>{{ item.name }}</b
              ><small>{{ item.search }}</small></span
            ><ArrowRight />
          </button>
          <p v-if="!filtered.length">
            找不到这个供应商，可以返回添加自定义服务。
          </p>
        </div>
        <template v-if="draft">
          <template v-if="panel === 'edit'">
            <p class="service-hint">
              {{
                builtin?.note ||
                "支持自建中转和本机服务。填写密钥后将请求所填地址的模型目录，请先确认域名。"
              }}
            </p>
            <div class="bar links" v-if="builtin">
              <button
                v-for="[field, label] of [
                  ['home', '官网'],
                  ['key', '申请密钥'],
                  ['pricing', '计费说明'],
                ]"
                class="text"
                :disabled="!!loading"
                @click="invoke('link', { id: builtin.id, field })"
              >
                {{ label }}<ArrowUpRight />
              </button>
            </div>
            <fieldset :disabled="!!loading" class="service-fields">
              <label
                >显示名称<input
                  placeholder="例如 个人账号"
                  v-model="draft.name"
                  maxlength="56"
              /></label>
              <template v-if="!builtin">
                <label
                  >接口协议<select
                    v-model="draft.protocol"
                    @change="resetBinding"
                  >
                    <option value="openai">OpenAI Chat Completions</option>
                    <option value="anthropic">Anthropic Messages</option>
                  </select></label
                >
                <label
                  >API 地址<input
                    class="mono"
                    placeholder="https://example.com/v1"
                    v-model.trim="draft.endpoint"
                    @input="resetBinding"
                /></label>
              </template>
              <label v-else-if="Object.keys(builtin.regions).length"
                >服务地域<select
                  v-model="draft.endpoint"
                  @change="resetBinding"
                >
                  <option :value="builtin.endpoint">中国大陆</option>
                  <option v-for="(v, k) of builtin.regions" :value="v">
                    {{ k }}
                  </option>
                </select></label
              >
              <label v-if="draft.kind === 'bailian'"
                >业务空间<input
                  v-model.trim="draft.workspace"
                  placeholder="可选 · Workspace ID"
                  @input="resetBinding"
              /></label>
              <label
                >API Key
                <div class="bar">
                  <input
                    autocomplete="off"
                    spellcheck="false"
                    :type="reveal ? 'text' : 'password'"
                    v-model.trim="secret"
                    :placeholder="
                      savedKey
                        ? '已加密保存，留空保留'
                        : builtin
                          ? '粘贴密钥后自动获取模型'
                          : '无认证的服务可留空'
                    "
                    @input="auto"
                  /><button
                    class="text"
                    @click="reveal = !reveal"
                    :title="reveal ? '隐藏密钥' : '显示密钥'"
                  >
                    <EyeOff v-if="reveal" /><Eye v-else /></button
                  ><button
                    v-if="savedKey && !builtin"
                    class="text"
                    @click="
                      clear = true;
                      secret = '';
                    "
                  >
                    清除
                  </button>
                </div></label
              >
              <label
                >模型
                <div class="bar">
                  <input
                    v-model.trim="draft.model"
                    :placeholder="
                      draft.kind === 'volc'
                        ? '模型或 ep-… 接入点'
                        : '选择或手填模型 ID'
                    "
                  /><button @click="open('model')">
                    选择模型<ChevronDown />
                  </button></div
              ></label>
              <div class="bar inline-tools">
                <small class="grow">{{ draft.models.length }} 个模型</small>
                <button @click="discover()" class="text">
                  <RefreshCcw />获取模型列表
                </button>
                <button @click="discover(true)" class="text">
                  <Plug />测试连接
                </button>
              </div>
              <p v-if="unavailable">
                未在目录中找到该 ID，仍可保存为手动模型。
              </p>
              <p v-if="modelInfo">
                {{ modelInfo.name }} ·
                {{
                  modelInfo.context
                    ? modelInfo.context.toLocaleString() + " 上下文"
                    : "上下文未知"
                }}
                · {{ money(modelInfo.price) }}
              </p>
              <details>
                <summary><SlidersHorizontal /> 限流、推理和计费</summary>
                <p class="wrap" v-if="builtin">
                  {{ draft.endpoint }} ·
                  {{
                    draft.protocol === "openai"
                      ? "Chat Completions"
                      : "Messages"
                  }}
                </p>
                <label
                  >并发上限<input
                    min="1"
                    :max="maxRequests"
                    type="number"
                    v-model.number="draft.concurrency"
                /></label>
                <label
                  >请求超时（秒）<input
                    type="number"
                    min="10"
                    max="600"
                    v-model.number="draft.timeout"
                /></label>
                <label
                  >每分钟请求<input
                    type="number"
                    min="0"
                    v-model.number="draft.rpm"
                /></label>
                <label
                  >每分钟 Token<input
                    type="number"
                    min="0"
                    v-model.number="draft.tpm"
                /></label>
                <p>
                  填 0 不限速。推理选项需模型支持，服务报错时可恢复服务默认值。
                </p>
                <label
                  >推理策略<select v-model="draft.reasoning">
                    <option value="auto">自动 · 按模型适配</option>
                    <option value="default">服务默认</option>
                    <option value="off">关闭</option>
                    <option value="low">低</option>
                    <option value="high">高</option>
                  </select></label
                >
                <label v-if="draft.model"
                  >自定义单价<input
                    class="switch"
                    type="checkbox"
                    :checked="!!currentPrice"
                    @change="priceToggle"
                /></label>
                <template v-if="currentPrice"
                  ><label
                    >计费单位<select v-model="currentPrice.currency">
                      <option>CNY</option>
                      <option>USD</option>
                      <option value="quota">订阅额度</option>
                    </select></label
                  >
                  <template v-if="currentPrice.currency !== 'quota'"
                    ><label
                      >输入单价<input
                        type="number"
                        min="0"
                        step="any"
                        v-model.number="currentPrice.input" /></label
                    ><label
                      >输出单价<input
                        type="number"
                        min="0"
                        step="any"
                        v-model.number="
                          currentPrice.output
                        " /></label></template
                ></template>
                <p>
                  按当前模型每百万 Token
                  设置。两项都大于零时估算费用，不含缓存折扣。
                </p>
              </details>
            </fieldset>
          </template>
          <template v-else-if="panel === 'model'">
            <button
              v-if="query.trim() && !list.some((m) => m.id === query.trim())"
              :disabled="!!loading"
              class="manual"
              @click="choose(query)"
            >
              使用手动 ID · {{ query.trim() }}
            </button>
            <div
              class="pick-line"
              v-for="m of list.slice(0, limit)"
              :key="m.id"
            >
              <button
                class="text star"
                :aria-label="
                  (draft.favorites.includes(m.id) ? '取消收藏 ' : '收藏 ') +
                  m.id
                "
                :disabled="!!loading"
                @click="favorite(m.id)"
              >
                <Star
                  :fill="
                    draft.favorites.includes(m.id) ? 'currentColor' : 'none'
                  "
                />
              </button>
              <button
                class="text model-line"
                :disabled="!!loading"
                @click="choose(m.id)"
              >
                <div class="grow">
                  <b>{{ m.name }}</b
                  ><small class="mono" v-if="m.id !== m.name">{{ m.id }}</small>
                  <small
                    >{{
                      m.context
                        ? m.context.toLocaleString() + " 上下文"
                        : "上下文未知"
                    }}
                    · 推理{{ supported(m.reasoning) }} · JSON
                    {{ supported(m.json) }} · {{ money(m.price) }}</small
                  >
                </div>
                <Check v-if="draft.model === m.id" />
              </button>
            </div>
            <button
              v-if="list.length > limit"
              class="text"
              @click="limit += 80"
            >
              显示更多（{{ list.length - limit }}）
            </button>
            <p class="empty-model" v-if="!list.length">
              这里还没有可选模型。可刷新列表，或在上方直接输入模型 ID。
            </p>
            <p v-if="!editing">选择后立即切换当前供应商和模型。</p>
          </template>
          <template v-else-if="panel === 'delete'">
            <p class="wrap">
              删除「{{
                draft.name
              }}」及其本地密钥、目录和偏好。保留翻译记忆、历史用量和迁移备份。{{
                draft.id === active?.id ? "删除后需要手动选择其他账号。" : ""
              }}
            </p>
          </template>
          <template v-else-if="panel === 'test'">
            <p class="wrap">
              向 {{ draft.name }} 的
              {{ draft.model }} 发送一条内置技能样本。将消耗 Token
              或订阅额度，不发送个人译稿。
            </p>
            <p class="mono example">
              [OnSucceedAttack] [Laceration] 횟수 2 증가
            </p>
          </template>
          <template v-else-if="panel === 'result' && test">
            <b class="wrap">{{ draft.name }} · {{ draft.model }}</b>
            <p class="example wrap">{{ test.source }}</p>
            <p class="example wrap">{{ test.cn }}</p>
            <p class="bar">
              <CircleAlert v-if="test.issues?.length" /><CheckCircle2
                v-else
              />{{ test.issues?.join(" · ") || "通过结构检查" }}
            </p>
            <p>首字节 {{ test.first }} ms　总耗时 {{ test.ms }} ms</p>
            <p>
              输入 {{ test.input ?? "—" }}　输出
              {{ test.output ?? "—" }} Token　{{
                test.cost != null
                  ? "约 " + test.cost.toFixed(6) + " " + test.currency
                  : test.allowance != null
                    ? "额度 " + test.allowance
                    : "暂无费用估算"
              }}
            </p>
          </template>
          <template v-else-if="panel === 'usage'">
            <b>{{ draft.name }}</b>
            <p v-if="!usage.length">暂无调用记录。</p>
            <article v-for="r in usage" class="usage-item">
              <b class="wrap">{{ r.model }} · {{ r.calls }} 次响应</b>
              <p>
                输入 {{ r.input ?? "—" }} · 输出 {{ r.output ?? "—" }} · 缓存
                {{ r.cached ?? "—" }} · 推理 {{ r.reasoning ?? "—" }}
              </p>
              <p>
                {{
                  r.cost == null
                    ? "暂无估价"
                    : "估算 " +
                      r.cost.toFixed(6) +
                      " " +
                      (r.currency === "unknown"
                        ? "（旧版未记币种）"
                        : r.currency)
                }}{{
                  r.allowance != null
                    ? " · 订阅用量 " + r.allowance.toFixed(6)
                    : ""
                }}
              </p>
            </article>
            <p>统计按模型和币种区分。费用按当时单价估算，以平台账单为准。</p>
          </template>
        </template>
        <div
          class="service-footer"
          v-if="
            loading ||
            problem ||
            hint ||
            ['edit', 'test', 'delete'].includes(panel)
          "
        >
          <p class="bar wrap" role="status" v-if="loading">
            <LoaderCircle class="spin" />{{
              loading === "test" ? "正在翻译样本…" : "正在处理…"
            }}
          </p>
          <p v-else-if="problem" class="wrap warning" role="alert">
            {{ problem }}
          </p>
          <p v-else-if="hint" class="wrap" role="status">{{ hint }}</p>
          <div
            class="bar end"
            v-if="['edit', 'test', 'delete'].includes(panel)"
          >
            <button @click="close" :disabled="!!loading">取消</button>
            <template v-if="panel === 'edit'"
              ><button :disabled="!!loading" @click="store()">直接保存</button
              ><button
                class="primary"
                :disabled="!!loading"
                @click="store(true)"
              >
                测试并保存
              </button></template
            >
            <button
              class="primary"
              v-if="panel === 'delete'"
              :disabled="!!loading"
              @click="remove"
            >
              确认删除
            </button>
            <button
              class="primary"
              v-if="panel === 'test'"
              :disabled="!!loading"
              @click="translate"
            >
              确认测试
            </button>
          </div>
        </div>
      </section>
    </div>
  </Teleport>
</template>
