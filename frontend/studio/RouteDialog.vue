<script setup lang="ts">
import { ref, computed, watch } from "vue";
import {
  SlidersHorizontal,
  Split,
  UserRound,
  X,
  Plus,
  ArrowUp,
  ArrowDown,
  GripVertical,
  Check,
  Cable,
  Route,
} from "lucide-vue-next";
import Overlay from "../Overlay.vue";
import ProviderLogo from "../ProviderLogo.vue";
import type { Status, Profile, RouteChange, RouteSettings } from "../bridge";

const props = defineProps<{
  target: string;
  status: Status;
  open: boolean;
  busy: boolean;
  commit: (change: RouteChange) => Promise<boolean>;
}>();
const emit = defineEmits<{ close: []; create: [custom: boolean] }>();
const order = ref<string[]>([]),
  enabled = ref(false),
  drag = ref(""),
  hover = ref(""),
  problem = ref("");
const parallel = ref(false),
  expanded = ref("");
const settings = ref<Record<string, RouteSettings>>({});
function max(p: Profile) {
  return p.kind === "deepseek" ? 2000 : p.kind === "go" ? 20 : 4096;
}
const strategy = computed(() =>
  !enabled.value ? "single" : parallel.value ? "parallel" : "failover",
);
function mode(choice: string) {
  enabled.value = choice !== "single";
  parallel.value = choice === "parallel";
}
const accounts = computed(() => props.status.services?.accounts ?? []);
const routes = computed(() =>
  order.value
    .map((id) => accounts.value.find((p) => p.id === id))
    .filter((p): p is Profile => !!p),
);
const available = computed(() =>
  accounts.value.filter((p) => !order.value.includes(p.id)),
);
watch(
  () => props.open,
  (v) => {
    if (!v) return;
    const service = props.status.services;
    order.value = Array.from(
      new Set(
        [service?.active, ...(service?.backups ?? [])].filter(
          (id): id is string =>
            !!id && accounts.value.some((p) => p.id === id && !!p.model),
        ),
      ),
    );
    enabled.value = !!service?.fallback;
    parallel.value = !!service?.parallel;
    expanded.value = props.target;
    settings.value = Object.fromEntries(
      accounts.value.map((p) => [
        p.id,
        { id: p.id, model: p.model, concurrency: p.concurrency },
      ]),
    );
    problem.value = drag.value = hover.value = "";
  },
  { immediate: true },
);
function move(i: number, target: number) {
  if (
    props.busy ||
    target < 0 ||
    target >= order.value.length ||
    i === target ||
    i < 0
  )
    return;
  const ids = [...order.value];
  ids.splice(target, 0, ...ids.splice(i, 1));
  order.value = ids;
}
function add(id: string) {
  if (!order.value.includes(id)) {
    order.value.push(id);
    if (order.value.length > 1) enabled.value = true;
  }
}
function start(e: PointerEvent, id: string) {
  if (props.busy || e.button !== 0) return;
  drag.value = id;
  (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
}
function over(e: PointerEvent) {
  if (!drag.value) return;
  const target = document
    .elementFromPoint(e.clientX, e.clientY)
    ?.closest<HTMLElement>("[data-route-id]");
  hover.value = target?.dataset.routeId || "";
}
function finish() {
  if (hover.value)
    move(order.value.indexOf(drag.value), order.value.indexOf(hover.value));
  reset();
}
function reset() {
  hover.value = drag.value = "";
}
async function store() {
  if (props.busy || !order.value.length) return;
  problem.value = "";
  const changed = routes.value
    .map((p) => settings.value[p.id])
    .filter(
      (s, i) =>
        s.model !== routes.value[i].model ||
        s.concurrency !== routes.value[i].concurrency,
    );
  for (const p of routes.value) {
    const value = settings.value[p.id];
    if (
      !value.model?.trim() ||
      !Number.isInteger(value.concurrency) ||
      value.concurrency < 1 ||
      value.concurrency > max(p)
    ) {
      expanded.value = p.id;
      problem.value =
        "请填写 " +
        p.name +
        " 的模型 ID 和 1 到 " +
        max(p) +
        " 之间的整数并发。";
      return;
    }
  }
  const change: RouteChange = {
    id: order.value[0],
    backups: order.value.slice(1),
    enabled: enabled.value && order.value.length > 1,
  };
  if (parallel.value && change.enabled) change.parallel = true;
  if (changed.length)
    change.settings = changed.map((setting) => ({ ...setting }));
  if (await props.commit(change)) emit("close");
  else problem.value = "保存失败，账号设置可能已变化。请重新检查线路。";
}
</script>
<template>
  <Overlay :open="open" label="配置翻译路由" @close="!busy && emit('close')">
    <section class="routing-dialog">
      <div class="modal-head bar">
        <Route />
        <h2 class="grow">配置翻译路由</h2>
        <button
          class="text"
          aria-label="关闭路由设置"
          :disabled="busy"
          @click="emit('close')"
        >
          <X />
        </button>
      </div>
      <div class="tabs strategies">
        <button
          :disabled="busy"
          :aria-pressed="strategy === 'single'"
          @click="mode('single')"
        >
          <UserRound />仅主模型
        </button>
        <button
          :disabled="busy"
          :aria-pressed="strategy === 'failover'"
          @click="mode('failover')"
        >
          <Route />按序回退
        </button>
        <button
          :disabled="busy"
          :aria-pressed="strategy === 'parallel'"
          @click="mode('parallel')"
        >
          <Split />并行分流
        </button>
      </div>
      <p class="route-explainer" :key="strategy">
        {{
          strategy === "parallel"
            ? "不同批次同时分给多条线路，各自限流和计费。失败的批次可能转交其余线路。"
            : strategy === "failover"
              ? "从第一行开始，当前服务不可用时按顺序切换到下一行。"
              : "只使用第一行的模型，保留其他线路供后续切换。"
        }}
        <span v-if="order.length < 2 && enabled">请至少连接两个账号。</span>
      </p>
      <TransitionGroup name="chain" tag="ol" class="route-order">
        <li
          v-for="(p, i) in routes"
          :key="p.id"
          :data-route-id="p.id"
          :class="{
            drag: drag === p.id,
            over: hover === p.id && drag !== p.id,
            muted: i && !enabled,
          }"
        >
          <div class="route-line">
            <button
              class="text grip"
              :aria-label="'移动 ' + p.name"
              :disabled="busy || order.length === 1"
              @pointerdown.prevent="start($event, p.id)"
              @pointermove="over"
              @pointerup="finish"
              @pointercancel="reset"
              @lostpointercapture="reset"
              @keydown.up.prevent="move(i, i - 1)"
              @keydown.down.prevent="move(i, i + 1)"
            >
              <GripVertical />
            </button>
            <small class="route-position">{{
              parallel
                ? "并行 " + (i + 1)
                : !i
                  ? "主线路"
                  : enabled
                    ? "备用 " + i
                    : "已停用"
            }}</small>
            <ProviderLogo :kind="p.kind" /><span class="grow"
              ><b class="trim">{{ p.name }}</b
              ><small class="mono trim" :title="settings[p.id]?.model"
                >{{ settings[p.id]?.model }} · 并发
                {{ settings[p.id]?.concurrency }}</small
              ></span
            >
            <button
              class="text change-worker"
              :aria-label="'配置 ' + p.name"
              :aria-expanded="expanded === p.id"
              title="模型和并发"
              @click="expanded = expanded === p.id ? '' : p.id"
              :disabled="busy"
            >
              <SlidersHorizontal />
            </button>
            <button
              class="text"
              :aria-label="'上移 ' + p.name"
              :disabled="busy || !i"
              @click="move(i, i - 1)"
            >
              <ArrowUp />
            </button>
            <button
              class="text"
              :aria-label="'下移 ' + p.name"
              :disabled="busy || i === order.length - 1"
              @click="move(i, i + 1)"
            >
              <ArrowDown />
            </button>
            <button
              class="text"
              :aria-label="'断开 ' + p.name"
              :disabled="busy || order.length === 1"
              title="从线路断开，保留账号"
              @click="order.splice(i, 1)"
            >
              <X />
            </button>
          </div>
          <Transition name="unfold"
            ><div v-if="expanded === p.id" class="preview-fold">
              <div>
                <div class="worker-options">
                  <label
                    >模型 ID<input
                      :aria-label="p.name + ' 模型 ID'"
                      :disabled="busy"
                      :list="'models-' + i"
                      v-model.trim="settings[p.id].model"
                      spellcheck="false"
                  /></label>
                  <datalist :id="'models-' + i">
                    <option
                      v-for="m of p.models
                        .filter((m) => !m.other)
                        .slice(0, 300)"
                      :value="m.id"
                      :key="m.id"
                    >
                      {{ m.name }}
                    </option>
                  </datalist>
                  <label
                    >并发上限<input
                      type="number"
                      :aria-label="p.name + ' 并发上限'"
                      :disabled="busy"
                      v-model.number="settings[p.id].concurrency"
                      min="1"
                      :max="max(p)"
                  /></label>
                </div>
              </div></div
          ></Transition>
        </li>
      </TransitionGroup>
      <p v-if="!routes.length" class="no-route">
        选择下方账号作为主线路，或者先添加供应商。
      </p>
      <section v-if="available.length" class="candidates">
        <h3>未连接的账号</h3>
        <button
          v-for="p in available"
          :key="p.id"
          :disabled="busy || !p.model"
          @click="add(p.id)"
          :aria-label="'连接 ' + p.name"
        >
          <ProviderLogo :kind="p.kind" /><b class="trim">{{ p.name }}</b
          ><span class="mono grow trim">{{ p.model || "未选择模型" }}</span
          ><Plus />
        </button>
      </section>
      <div class="bar create-line">
        <button class="text" :disabled="busy" @click="emit('create', false)">
          <Plus />添加内置供应商
        </button>
        <button class="text" :disabled="busy" @click="emit('create', true)">
          <Cable />添加自定义供应商
        </button>
      </div>
      <p v-if="problem" class="danger" role="alert">{{ problem }}</p>
      <div class="bar route-close">
        <small class="grow">配置后会与模型设置同步</small
        ><button :disabled="busy" @click="emit('close')">取消</button
        ><button
          class="primary"
          :disabled="busy || !routes.length || (enabled && routes.length < 2)"
          @click="store"
        >
          <Check />保存线路
        </button>
      </div>
    </section>
  </Overlay>
</template>
<style scoped>
.routing-dialog {
  width: 630px;
  overflow: auto;
  padding: 0 22px;
  overscroll-behavior: contain;
}
.strategies {
  margin: 14px 0 0;
  border-bottom: 1px solid var(--line);
}
.route-explainer {
  margin: 12px 0 16px;
  animation: ink 0.18s var(--ease);
}
.route-explainer span {
  color: var(--warn);
}
.route-line {
  display: flex;
  align-items: center;
  gap: 6px;
}
.change-worker[aria-expanded="true"] {
  color: var(--accent);
  background: var(--selected);
}
.worker-options {
  display: grid;
  gap: 9px;
  grid-template-columns: minmax(0, 1fr) 100px;
  padding: 14px 8px 3px 38px;
}
.worker-options label {
  display: grid;
  gap: 5px;
  color: var(--muted);
  font-size: 12px;
}
.worker-options input {
  color: var(--fg);
}
.route-order {
  margin: 0;
  padding: 0;
  position: relative;
}
.route-order li {
  list-style: none;
  display: block;
  position: relative;
  border: 1px solid var(--line);
  border-radius: 7px;
  background: var(--card);
  padding: 11px 9px 11px 6px;
  margin-bottom: 13px;
  transition:
    border-color 0.17s,
    opacity 0.16s;
}
.route-order li + li:before {
  position: absolute;
  content: "";
  left: 20px;
  height: 14px;
  top: -15px;
  border-left: 2px dotted var(--stroke);
}
.route-order li.muted {
  opacity: 0.72;
}
.route-order li:first-child {
  border-color: var(--accent);
}
.route-order li:first-child .route-position {
  color: var(--accent);
  font-weight: 600;
}
.route-order li.drag {
  opacity: 0.48;
}
.route-order li.over {
  background: var(--selected);
  border-color: var(--accent);
}
.route-order .grip {
  touch-action: none;
  cursor: grab;
}
.route-order .grip:active {
  cursor: grabbing;
}
.route-position {
  width: 52px;
}
.route-order .grow {
  display: grid;
  margin-left: 3px;
}
.route-order li.chain-move {
  transition: transform 220ms var(--glide);
}
.chain-enter-active,
.chain-leave-active {
  transition:
    opacity 0.18s,
    transform 0.18s;
}
.chain-enter-from,
.chain-leave-to {
  opacity: 0;
  transform: translateY(-5px);
}
.candidates {
  margin-top: 24px;
}
.candidates h3 {
  font-size: 13px;
  color: var(--muted);
  font-weight: 550;
  margin-bottom: 6px;
}
.candidates button {
  width: 100%;
  border: none;
  padding: 10px 7px;
  gap: 10px;
  text-align: left;
}
.candidates span {
  color: var(--muted);
}
.create-line {
  padding: 8px 0 15px;
}
.route-close {
  position: sticky;
  bottom: 0;
  z-index: 1;
  padding: 16px 0;
  background: var(--card);
  border-top: 1px solid var(--line);
}
.no-route {
  padding: 20px 14px;
  background: var(--side);
  margin-bottom: 6px;
}
@media (max-width: 570px) {
  .routing-dialog {
    padding-inline: 12px;
  }
  .strategies {
    gap: 10px;
  }
  .strategies button {
    font-size: 12px;
    gap: 4px;
  }
  .strategies button svg {
    display: none;
  }
  .route-line {
    gap: 2px;
  }
  .worker-options {
    padding-left: 8px;
    grid-template-columns: minmax(0, 1fr) 76px;
  }
  .route-order li {
    gap: 2px;
    padding-inline: 3px;
  }
  .route-position {
    width: 44px;
    font-size: 11px;
  }
  .route-order .provider-logo {
    display: none;
  }
  .route-order li button.text {
    min-width: 26px;
    padding: 4px;
  }
  .route-close small {
    display: none;
  }
  .route-close {
    justify-content: flex-end;
  }
}
</style>
