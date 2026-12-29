<script setup lang="ts">
import {
  computed,
  onBeforeUnmount,
  onMounted,
  ref,
  shallowRef,
  watch,
} from "vue";
import type { Box } from "./board";
import type { LiveLane, Delivery } from "../bridge";

const props = defineProps<{
  boxes: Record<string, Box>;
  workers: { node: string; id: string; color?: string; lane?: LiveLane }[];
  showText: boolean;
  active: string[];
  flows: string[];
  highlight: string;
  run: boolean;
  revision: number;
  tape: Delivery[];
}>();
const canvas = ref<SVGSVGElement>();
const feed = ref<Box>();
const shown = ref(true);
const motion = matchMedia("(prefers-reduced-motion: reduce)");
const moving = ref(!motion.matches);
const replay = ref(0);
let layout: ResizeObserver | undefined,
  visibility: IntersectionObserver | undefined;
let timer = 0;
function measure() {
  const el = canvas.value;
  const receipt = el
    ?.closest(".routing-workspace")
    ?.querySelector(".feed-card");
  if (!el || !receipt) return;
  const frame = el.getBoundingClientRect();
  const card = receipt.getBoundingClientRect();
  const field = el.closest<HTMLElement>(".network-field");
  const inset = field ? parseFloat(getComputedStyle(field).paddingBottom) : 0;
  feed.value = {
    x: card.left - frame.left,
    y: Math.max(frame.height + inset, card.top - frame.top),
    w: card.width,
    h: card.height,
  };
}
watch(() => !!props.boxes.draft, measure, { flush: "post" });
function link(
  from: string,
  to: string,
  l: Box,
  r: Box,
  delay: number,
  outlet = 0,
  inlet = 0,
) {
  const lx = l.x + l.w / 2,
    ly = l.y + l.h / 2,
    rx = r.x + r.w / 2,
    ry = r.y + r.h / 2;
  const spaceX = Math.abs(lx - rx) - (l.w + r.w) * 0.5,
    spaceY = Math.abs(ly - ry) - (l.h + r.h) * 0.5;
  const across = (from === "hub" || to === "check") && spaceX > 7;
  const vertical =
    !across &&
    (spaceX < 4 ||
      (spaceY > spaceX && Math.abs(ly - ry) > 1.6 * Math.abs(lx - rx)));
  const a = vertical ? lx : l.x + (lx < rx ? l.w : 0);
  const b = vertical ? l.y + (ly < ry ? l.h : 0) : ly + l.h * outlet;
  const c = vertical ? rx : r.x + (lx < rx ? 0 : r.w);
  const d = vertical ? r.y + (ly < ry ? 0 : r.h) : ry + r.h * inlet;
  const sx = vertical ? 0 : (c - a) * 0.53,
    sy = vertical ? (d - b) * 0.53 : 0;
  const path =
    "M" +
    a +
    " " +
    b +
    " C" +
    (a + sx) +
    " " +
    (b + sy) +
    ", " +
    (c - sx) +
    " " +
    (d - sy) +
    ", " +
    c +
    " " +
    d;
  return { from, to, d: path, start: [a, b], end: [c, d], delay };
}
const workerNodes = computed<string[]>((last) => {
  const nodes = props.workers.map((w) => w.node);
  return last?.length === nodes.length && last.every((n, i) => nodes[i] === n)
    ? last
    : nodes;
});
const wires = computed(() => {
  const b = props.boxes;
  const lines: ReturnType<typeof link>[] = [];
  function add(from: string, to: string, delay = 0, outlet = 0, inlet = 0) {
    if (b[from] && b[to])
      lines.push(link(from, to, b[from], b[to], delay, outlet, inlet));
  }
  const spread = (i: number, n: number) =>
    n > 1 ? (i / (n - 1) - 0.5) * 0.62 : 0;
  const inputs = ["kr", "en", "jp"].filter((id) => b[id]);
  inputs.forEach((from, i) => add(from, "hub", 0, 0, spread(i, inputs.length)));
  add("memory", "hub");
  add("terms", "hub");
  const routes = ["rules", ...workerNodes.value].filter((id) => b[id]);
  routes.forEach((to, i) => {
    const port = spread(i, routes.length);
    add("hub", to, 240, port);
    add(to, "check", 490, 0, port);
  });
  add("check", "draft", 740);
  const bottom = b.draft;
  if (bottom && feed.value) {
    const receipt = feed.value;
    const x = bottom.x + bottom.w / 2,
      y = bottom.y + bottom.h;
    const left = receipt.x - 8,
      join = receipt.y - 10,
      end = receipt.y - 1;
    const radius = Math.max(0, Math.min(10, (join - y) * 0.5));
    const narrow = receipt.w < 610;
    const d = narrow
      ? "M" + x + " " + y + " V" + receipt.y
      : "M" +
        x +
        " " +
        y +
        " V" +
        (join - radius) +
        " Q" +
        x +
        " " +
        join +
        " " +
        (x - radius) +
        " " +
        join +
        " H" +
        (left + 9) +
        " Q" +
        left +
        " " +
        join +
        " " +
        left +
        " " +
        end;
    lines.push({
      from: "draft",
      to: "feed",
      d,
      start: [x, y],
      end: narrow ? [x, receipt.y] : [left, end],
      delay: 940,
    });
  }
  return lines;
});
const hues = computed(
  () => new Map(props.workers.map((w) => [w.node, w.color])),
);
const tone = (edge: ReturnType<typeof link>) =>
  hues.value.get(edge.from) || hues.value.get(edge.to);
const bright = (edge: ReturnType<typeof link>) =>
  props.active.includes(edge.from) && props.active.includes(edge.to);
const flowing = (edge: ReturnType<typeof link>) =>
  props.flows.includes(edge.from) && props.flows.includes(edge.to);
const near = (edge: ReturnType<typeof link>) =>
  edge.to === props.highlight || edge.from === props.highlight;
const traveling = computed(
  () => moving.value && shown.value && (props.run || replay.value > 0),
);
function presence() {
  moving.value = !document.hidden && !motion.matches;
}
watch(
  () => props.revision,
  (v) => {
    clearTimeout(timer);
    if (moving.value && v && shown.value) {
      replay.value++;
      timer = window.setTimeout(() => (replay.value = 0), 1670);
    }
  },
);
// An active transfer must reach the core even when a faster batch arrives.
// Keep the latest waiting sample per visible lane, never an unbounded backlog.
const receipts = shallowRef<Delivery[]>([]);
const waiting = new Map<string, Delivery>();
const lanes = computed(() =>
  props.workers
    .filter((w) => w.id && props.boxes.hub && props.boxes[w.node])
    .map((w) => w.id),
);
function clear() {
  receipts.value = [];
  waiting.clear();
}
watch([moving, shown], ([animate, visible]) => {
  if (!animate || !visible) clear();
});
watch(lanes, (ids) => {
  for (const id of waiting.keys()) if (!ids.includes(id)) waiting.delete(id);
  if (receipts.value.some((e) => !ids.includes(e.id)))
    receipts.value = receipts.value.filter((e) => ids.includes(e.id));
});
let last = props.tape.at(-1)?.seq ?? 0;
watch(
  () => props.tape,
  (list) => {
    if (!list.length) {
      last = 0;
      clear();
      return;
    }
    const recent = list.filter((t) => t.seq > last);
    last = list.at(-1)!.seq;
    if (!recent.length || !moving.value || !shown.value) return;
    for (const entry of recent)
      if (lanes.value.includes(entry.id)) waiting.set(entry.id, entry);
    advance();
  },
);
function advance(done?: number) {
  const active = receipts.value.filter((t) => t.seq !== done);
  for (const [id, entry] of waiting) {
    if (active.length >= 12) break;
    if (active.some((t) => t.id === id)) continue;
    active.push(entry);
    waiting.delete(id);
  }
  if (done !== undefined || active.length !== receipts.value.length)
    receipts.value = active;
}
const returning = computed(() =>
  receipts.value
    .map((entry) => {
      const worker = props.workers.find((w) => w.id === entry.id);
      const wire = wires.value.find(
        (w) => w.from === "hub" && w.to === worker?.node,
      );
      const span = wire ? Math.abs(wire.start[0] - wire.end[0]) : 0;
      const length = Math.min(7, Math.floor((span - 9) / 11));
      const chars = Array.from(entry.text.trim());
      const show = props.showText && length >= 3 && chars.length;
      const label = show
        ? chars.length > length
          ? chars.slice(0, length - 1).join("") + "…"
          : entry.text.trim()
        : entry.count + " 条";
      const width = show
        ? Math.min(length, chars.length) * 11 + 8
        : Math.min(50, Math.max(span, 36));
      return { ...entry, wire, label, width, color: worker?.color };
    })
    .filter((r) => r.wire),
);

onMounted(() => {
  const root = canvas.value?.parentElement;
  if (!root) return;
  layout = new ResizeObserver(measure);
  layout.observe(root);
  const workspace = root.closest(".routing-workspace");
  if (workspace) layout.observe(workspace);
  visibility = new IntersectionObserver(([entry]) => {
    shown.value = entry.isIntersecting;
  });
  visibility.observe(root);
  motion.addEventListener("change", presence);
  document.addEventListener("visibilitychange", presence);
  presence();
  measure();
});
onBeforeUnmount(() => {
  clearTimeout(timer);
  layout?.disconnect();
  visibility?.disconnect();
  motion.removeEventListener("change", presence);
  document.removeEventListener("visibilitychange", presence);
});
</script>
<template>
  <svg ref="canvas" class="wires" width="100%" height="100%" aria-hidden="true">
    <g
      v-for="wire in wires"
      :key="wire.from + wire.to"
      :class="{
        linked: bright(wire),
        near: near(wire),
        faint: highlight && !near(wire),
      }"
      :style="{ '--lane-tone': tone(wire) }"
      :data-from="wire.from"
      :data-to="wire.to"
    >
      <path :d="wire.d" class="wire" />
      <circle
        v-for="[x, y] of [wire.start, wire.end]"
        :cx="x"
        :cy="y"
        r="3.3"
        class="socket"
      />
      <g
        v-if="traveling && flowing(wire)"
        :key="replay"
        class="packet"
        :style="{
          offsetPath: 'path(&quot;' + wire.d + '&quot;)',
          animationDelay: wire.delay + 'ms',
          animationIterationCount: run ? 'infinite' : 1,
          animationDuration: run ? '1230ms' : '485ms',
        }"
      >
        <circle r="7" opacity=".17" />
        <circle r="3.4" />
      </g>
    </g>
  </svg>
  <svg
    v-if="returning.length && moving && shown"
    class="replies"
    width="100%"
    height="100%"
    aria-hidden="true"
  >
    <g
      v-for="r of returning"
      :key="r.seq"
      class="response"
      :style="{
        '--lane-tone': r.color,
        offsetPath: 'path(&quot;' + r.wire!.d + '&quot;)',
      }"
      @animationend="advance(r.seq)"
      :data-seq="r.seq"
      :data-lane="r.id"
    >
      <rect
        :x="-r.width / 2"
        y="-9"
        :width="r.width"
        height="18"
        rx="5"
        fill="var(--lane-tone,var(--button))"
      />
      <text x="0" y="4" fill="white" font-size="11" text-anchor="middle">
        {{ r.label }}
      </text>
    </g>
  </svg>
</template>
<style scoped>
.wires,
.replies {
  position: absolute;
  inset: 0;
  pointer-events: none;
  overflow: visible;
  color: var(--stroke);
  z-index: 1;
}
.replies {
  z-index: 7;
}
.wires g {
  transition:
    color 0.2s,
    opacity 0.18s;
}
.wires .linked {
  color: var(--lane-tone, var(--wire));
}
.wires .faint {
  opacity: 0.35;
}
.wires .near {
  color: var(--lane-tone, var(--accent));
}
.wire {
  stroke: currentColor;
  fill: none;
  stroke-width: 1.5;
  stroke-dasharray: 2 5;
  stroke-linecap: round;
}
.near .wire {
  stroke-width: 2;
}
.socket {
  stroke: currentColor;
  fill: var(--card);
  stroke-width: 1;
}
.near .socket,
.linked .socket {
  fill: currentColor;
  stroke: var(--card);
}
.packet,
.response {
  fill: var(--lane-tone, var(--accent));
  offset-anchor: 0 0;
  offset-rotate: 0deg;
  opacity: 0;
  animation: send 0.5s linear;
}
.response {
  animation: receive 0.82s cubic-bezier(0.25, 0.2, 0.7, 0.9);
}
.response text {
  font-weight: 570;
}
@keyframes send {
  from {
    offset-distance: 0%;
    opacity: 0;
  }
  9%,
  80% {
    opacity: 1;
  }
  90%,
  100% {
    offset-distance: 100%;
    opacity: 0;
  }
}
@keyframes receive {
  0% {
    offset-distance: 100%;
    opacity: 0;
    transform: scale(0.45);
  }
  24% {
    opacity: 1;
    transform: scale(0.94);
  }
  43%,
  57% {
    opacity: 1;
    transform: scale(1);
  }
  74% {
    opacity: 1;
    transform: scale(0.92);
  }
  100% {
    offset-distance: 0%;
    opacity: 0;
    transform: scale(0.3);
  }
}
</style>
