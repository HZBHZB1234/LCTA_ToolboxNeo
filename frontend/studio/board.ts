import {
  computed,
  ref,
  onMounted,
  onBeforeUnmount,
  shallowRef,
  useTemplateRef,
  watch,
  type Component,
  type ComputedRef,
} from "vue";
import { reduced } from "../motion";
import type { LiveLane, Delivery } from "../bridge";

export type CircuitCard = {
  id: string;
  node: string;
  title: string;
  subtitle: string;
  hint: string;
  group: "source" | "context" | "hub" | "worker" | "result" | "local";
  code?: string;
  account?: string;
  icon?: Component;
  brand?: string;
  badge?: string;
  packet?: Delivery;
  lane?: LiveLane;
  active?: boolean;
  missing?: boolean;
  meter?: number;
  click: () => void;
};
export type Box = { x: number; y: number; w: number; h: number };
export type Point = { x: number; y: number };
type CardStyle = {
  name?: string;
  accent?: string;
  hidden?: boolean;
  position?: Point;
  size?: number;
};
type Plan = {
  view: "flow" | "orbit";
  snap: boolean;
  locked: boolean;
  showText: boolean;
  cards: Record<string, CardStyle>;
};
const key = "neo.canvas.v1";
const fresh = (): Plan => ({
  view: "flow",
  snap: false,
  locked: false,
  showText: true,
  cards: {},
});
const clamp = (v: number, min = 0, max = 1) => Math.max(min, Math.min(v, max));
export const tones = [
  "",
  "#4167dc",
  "#0b9e8a",
  "#9552cc",
  "#da792a",
  "#cd4a73",
];
function read(): Plan {
  const result = fresh();
  try {
    const saved = JSON.parse(localStorage.getItem(key) || "null");
    if (!saved) return result;
    result.view = saved.view === "orbit" ? "orbit" : "flow";
    result.snap = saved.snap === true;
    result.showText = saved.showText !== false;
    result.locked = saved.locked === true;
    for (const [id, style] of Object.entries(saved.cards ?? {}) as [
      string,
      CardStyle,
    ][]) {
      if (!id || id === "__proto__" || !style) continue;
      const p = style.position;
      result.cards[id] = {
        name:
          typeof style.name === "string" ? style.name.slice(0, 28) : undefined,
        hidden: style.hidden === true,
        size: Number.isFinite(style.size) ? clamp(style.size!, 80, 155) : 100,
        accent:
          style.accent && tones.includes(style.accent) ? style.accent : "",
        position:
          p && Number.isFinite(p.x) && Number.isFinite(p.y)
            ? { x: clamp(p.x), y: clamp(p.y) }
            : undefined,
      };
    }
  } catch {}
  return result;
}

export function useBoard(
  cards: ComputedRef<CircuitCard[]>,
  preview: ComputedRef<boolean>,
  wiring: Readonly<{ value: boolean }>,
  inspect: () => void,
) {
  const field = useTemplateRef<HTMLElement>("field"),
    size = ref({ w: 1050, h: 330 });
  const saved = ref(read()),
    example = ref(fresh()),
    edit = ref(""),
    configuring = ref(false);
  const plan = computed({
    get: () => (preview.value ? example.value : saved.value),
    set: (value) => {
      if (preview.value) example.value = value;
      else saved.value = value;
    },
  });
  const custom = (id: string) => plan.value.cards[id] || {};
  const visible = computed(() =>
    cards.value.filter((c) => !custom(c.id).hidden),
  );
  // Layout only depends on card identity and order, not the live values.
  // Reusing these slots prevents geometry recalculation on every progress tick.
  type Slot = Pick<CircuitCard, "id" | "node" | "group">;
  const slots = computed<Slot[]>((last) => {
    const list = visible.value;
    if (
      last?.length === list.length &&
      last.every((c, i) => c.id === list[i].id && c.node === list[i].node)
    )
      return last;
    return list.map(({ id, node, group }) => ({ id, node, group }));
  });
  const workers = computed(() =>
    slots.value.filter((c) => c.group === "worker"),
  );
  const compact = computed(() => size.value.w < 620);
  const height = computed(() => {
    if (wiring.value)
      return Math.max(224, workers.value.length * (compact.value ? 96 : 58));
    if (compact.value) return 424 + Math.max(0, workers.value.length - 2) * 96;
    if (plan.value.view === "orbit")
      return Math.max(280, 55 * (workers.value.length + 1));
    return Math.max(224, (workers.value.length + 1) * 48);
  });
  let observer: ResizeObserver | undefined;
  function measure() {
    if (field.value)
      size.value = { w: field.value.clientWidth, h: field.value.clientHeight };
  }
  onMounted(() => {
    observer = new ResizeObserver(measure);
    observer.observe(field.value!);
    measure();
  });
  const history = shallowRef<string[]>([]);
  const future = shallowRef<string[]>([]);
  // The settings panel initializes blank controls for every visible card.
  // Opening it without making a change must not consume an undo step.
  function snapshot() {
    const cards = Object.fromEntries(
      Object.entries(saved.value.cards).filter(
        ([, style]) =>
          style.name ||
          style.position ||
          style.accent ||
          style.hidden ||
          (style.size && style.size !== 100),
      ),
    );
    return JSON.stringify({ ...saved.value, cards });
  }
  let baseline = snapshot();
  function store(snapshot: string) {
    baseline = snapshot;
    try {
      localStorage.setItem(key, snapshot);
    } catch {}
  }
  function persist() {
    if (preview.value) return;
    const next = snapshot();
    if (next === baseline) return;
    history.value = [...history.value.slice(-23), baseline];
    future.value = [];
    store(next);
  }
  function restore(redo: boolean) {
    if (preview.value || dragging.value || configuring.value) return;
    const [from, to] = redo ? [future, history] : [history, future];
    const snapshot = from.value.at(-1);
    if (!snapshot) return;
    const before = geometries.value;
    to.value = [...to.value, baseline];
    from.value = from.value.slice(0, -1);
    saved.value = JSON.parse(snapshot);
    store(snapshot);
    animateLayout(before);
  }
  const canUndo = computed(() => history.value.length > 0);
  const canRedo = computed(() => future.value.length > 0);
  function configure(id = "") {
    if (preview.value) return;
    edit.value = id || cards.value[0]?.id;
    if (!edit.value) return;
    for (const c of cards.value) plan.value.cards[c.id] ??= {};
    configuring.value = true;
  }
  function reset() {
    const before = geometries.value;
    plan.value = fresh();
    for (const c of cards.value) plan.value.cards[c.id] = {};
    persist();
    animateLayout(before);
  }
  function arrange(view: Plan["view"]) {
    const before = geometries.value;
    plan.value.view = view;
    for (const card of cards.value) {
      const style = plan.value.cards[card.id];
      if (style) delete style.position;
    }
    persist();
    animateLayout(before);
  }
  const dragging = ref("");
  const live = shallowRef<Point>();
  const front = ref("");
  const layout = computed(() => {
    const { w: width, h: height } = size.value;
    const boxes: Record<string, Box> = {};
    const narrow = compact.value;
    const patching = wiring.value;
    const total = workers.value.length + (patching ? 0 : 1);
    const workerIds = workers.value.map((c) => c.node);
    const fluid = width >= 820;
    const dense = height / Math.max(3, total) < 99;
    for (const c of slots.value) {
      const id = c.id;
      const style = custom(id);
      const slot = workerIds.indexOf(c.node);
      const slotNum = c.group === "local" ? 0 : slot + 1;
      const isWorker = c.group === "worker" || c.group === "local";
      let w = width * (isWorker ? 0.286 : c.group === "source" ? 0.157 : 0.177);
      let h =
        c.group === "hub"
          ? dense
            ? 74
            : 88
          : isWorker
            ? Math.min(
                height / total - 6,
                height / total < 77 ? 55 : dense ? 65 : 73,
              )
            : dense
              ? 56
              : 67;
      let cx = 0.5,
        cy = 0.5;
      if (patching) {
        w = width * (c.group === "hub" ? 0.27 : 0.49);
        cx = c.group === "hub" ? 0.165 : 0.725;
        cy = c.group === "hub" ? 0.5 : (slot + 0.5) / total;
        h = c.group === "hub" ? 88 : Math.min(74, height / total - 10);
      } else if (narrow) {
        const first = ["kr", "en", "jp"].indexOf(c.node);
        w = (width - 20) / 3;
        h = 71;
        if (first >= 0) {
          cx = (first + 0.5) / 3;
          cy = 36 / height;
        } else if (["hub", "terms", "memory"].includes(c.node)) {
          cx = (["terms", "hub", "memory"].indexOf(c.node) + 0.5) / 3;
          cy = 135 / height;
        } else if (isWorker) {
          const extra = slotNum >= 3;
          cx = extra ? 0.5 : (slotNum + 0.5) / 3;
          cy = (247 + Math.max(0, slotNum - 2) * 96) / height;
          h = 88;
          if (extra) w = width - 9;
        } else {
          cx = c.node === "check" ? 0.25 : 0.75;
          cy = 1 - 46 / height;
          w = width / 2 - 12;
          h = 76;
        }
      } else if (plan.value.view === "orbit") {
        const shares = ["kr", "terms", "en", "memory", "jp"];
        const l = shares.indexOf(c.node);
        if (l >= 0) {
          h = Math.min(60, height / 5 - 9);
          cx = 0.092;
          cy = (l + 0.5) / 5;
          w = width * 0.177;
        } else if (c.node === "hub") {
          cx = 0.397;
          cy = 0.5;
          w = width * 0.18;
        } else if (c.group === "result") {
          cx = 0.397;
          cy = c.node === "check" ? 0.135 : 0.865;
          w = width * 0.18;
        } else {
          cx = 0.845;
          cy = (slotNum + 0.5) / total;
          w = width * 0.285;
        }
      } else {
        switch (c.group) {
          case "source":
            cx = 0.083;
            cy = (["kr", "en", "jp"].indexOf(c.node) + 0.5) / 3;
            break;
          case "hub":
            cx = 0.32;
            cy = 0.5;
            break;
          case "context":
            cx = 0.32;
            cy = c.node === "terms" ? 1 / 6 : 5 / 6;
            break;
          case "result":
            cx = 0.908;
            cy = c.node === "check" ? 0.267 : 0.733;
            break;
          default:
            cx = 0.613;
            cy = (slotNum + 0.5) / total;
        }
        if (!fluid) {
          w = width * (isWorker ? 0.298 : c.group === "source" ? 0.163 : 0.18);
        }
      }
      w = Math.min(width, Math.round((w * (style.size ?? 100)) / 100));
      h = Math.round(h);
      const position = dragging.value === id ? live.value : style.position;
      const x = position ? position.x * (width - w) : cx * width - w / 2;
      const y = position ? position.y * (height - h) : cy * height - h / 2;
      boxes[c.node] = {
        x: Math.round(clamp(x, 0, width - w)),
        y: Math.round(clamp(y, 0, height - h)),
        w,
        h,
      };
    }
    return boxes;
  });
  // Cards and SVG endpoints always use the same frame, including a layout reset.
  const tween = shallowRef<Record<string, Box>>();
  const geometries = computed(() => tween.value ?? layout.value);
  let layoutFrame = 0;
  function cancelLayout() {
    cancelAnimationFrame(layoutFrame);
    tween.value = undefined;
  }
  function animateLayout(before: Record<string, Box>) {
    cancelLayout();
    if (reduced() || document.hidden) return;
    const began = performance.now();
    function step(now: number) {
      const elapsed = Math.max(0, now - began) / 205;
      if (elapsed >= 1) {
        tween.value = undefined;
        return;
      }
      const progress = 1 - Math.pow(1 - elapsed, 3);
      const blend = (a: number, b: number) => a + (b - a) * progress;
      const frame: Record<string, Box> = {};
      for (const [node, end] of Object.entries(layout.value)) {
        const from = before[node] ?? end;
        frame[node] = {
          x: blend(from.x, end.x),
          y: blend(from.y, end.y),
          w: blend(from.w, end.w),
          h: blend(from.h, end.h),
        };
      }
      tween.value = frame;
      layoutFrame = requestAnimationFrame(step);
    }
    step(began);
  }
  function transform(c: CircuitCard) {
    const box = geometries.value[c.node];
    if (!box) return;
    return {
      width: box.w + "px",
      height: box.h + "px",
      transform: "translate3d(" + box.x + "px," + box.y + "px,0)",
      zIndex: dragging.value === c.id ? 6 : front.value === c.id ? 4 : 2,
      "--card-tone": custom(c.id).accent || "var(--accent)",
    };
  }

  let start:
    | {
        id: string;
        pid: number;
        clientX: number;
        clientY: number;
        box: Box;
        el: HTMLElement;
        scroller: HTMLElement;
        top: number;
        bounds: DOMRect;
      }
    | undefined;
  let latest: PointerEvent | undefined;
  let frame = 0,
    skip = "",
    suppress = 0;
  function down(event: PointerEvent, c: CircuitCard) {
    if (plan.value.locked || event.button !== 0 || !event.isPrimary || start)
      return;
    cancelLayout();
    const el = event.currentTarget as HTMLElement;
    const scroller = field.value?.parentElement;
    if (!scroller) return;
    start = {
      id: c.id,
      pid: event.pointerId,
      clientX: event.clientX,
      clientY: event.clientY,
      box: geometries.value[c.node],
      el,
      scroller,
      top: scroller.scrollTop,
      bounds: scroller.getBoundingClientRect(),
    };
    el.setPointerCapture(event.pointerId);
  }
  function project(box: Box, dx: number, dy: number, snap: boolean) {
    const x = box.x + dx,
      y = box.y + dy;
    return {
      x: clamp(
        (snap ? Math.round(x / 16) * 16 : x) /
          Math.max(1, size.value.w - box.w),
      ),
      y: clamp(
        (snap ? Math.round(y / 16) * 16 : y) /
          Math.max(1, size.value.h - box.h),
      ),
    };
  }
  function move(event: PointerEvent) {
    if (!start || event.pointerId !== start.pid) return;
    const dx = event.clientX - start.clientX,
      dy = event.clientY - start.clientY;
    if (!dragging.value && Math.hypot(dx, dy) < 4) return;
    if (!dragging.value) live.value = project(start.box, 0, 0, false);
    front.value = dragging.value = start.id;
    latest = event;
    if (!frame) frame = requestAnimationFrame(paintDrag);
  }
  function paintDrag() {
    frame = 0;
    if (!start || !latest) return;
    const { bounds, scroller } = start;
    const y = latest.clientY;
    const speed = Math.min(
      14,
      Math.max(
        -14,
        y < bounds.top + 28
          ? (y - bounds.top - 28) / 2
          : y > bounds.bottom - 28
            ? (y - bounds.bottom + 28) / 2
            : 0,
      ),
    );
    if (speed && scroller.scrollHeight > scroller.clientHeight) {
      const before = scroller.scrollTop;
      scroller.scrollTop += speed;
      if (scroller.scrollTop !== before)
        frame = requestAnimationFrame(paintDrag);
    }
    live.value = dragPoint(start, latest);
  }
  function dragPoint(drag: NonNullable<typeof start>, event: PointerEvent) {
    return project(
      drag.box,
      event.clientX - drag.clientX,
      event.clientY - drag.clientY + drag.scroller.scrollTop - drag.top,
      plan.value.snap && !event.altKey,
    );
  }
  function finish(event: PointerEvent, cancel = false) {
    if (!start || event.pointerId !== start.pid) return;
    cancelAnimationFrame(frame);
    frame = 0;
    latest = undefined;
    const drag = start;
    start = undefined;
    if (dragging.value) {
      skip = drag.id;
      clearTimeout(suppress);
      suppress = window.setTimeout(() => (skip = ""), 250);
      if (!cancel) {
        const point = dragPoint(drag, event);
        plan.value.cards[drag.id] = { ...custom(drag.id), position: point };
        persist();
      }
      dragging.value = "";
      live.value = undefined;
    }
  }
  function click(c: CircuitCard, e: MouseEvent) {
    if (skip === c.id && e.detail > 0) {
      skip = "";
      return;
    }
    if (preview.value) inspect();
    else if (e.shiftKey) configure(c.id);
    else c.click();
  }
  function nudge(c: CircuitCard, event: KeyboardEvent) {
    if (
      !preview.value &&
      (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))
    ) {
      event.preventDefault();
      configure(c.id);
      return;
    }
    if (!event.altKey || plan.value.locked || !event.key.startsWith("Arrow"))
      return;
    event.preventDefault();
    cancelLayout();
    const delta = event.shiftKey ? 1 : 10;
    const dx =
      event.key === "ArrowLeft"
        ? -delta
        : event.key === "ArrowRight"
          ? delta
          : 0;
    const dy =
      event.key === "ArrowUp" ? -delta : event.key === "ArrowDown" ? delta : 0;
    plan.value.cards[c.id] = {
      ...custom(c.id),
      position: project(geometries.value[c.node], dx, dy, false),
    };
    front.value = c.id;
    persist();
  }
  function keyboard(e: KeyboardEvent) {
    if (
      e.defaultPrevented ||
      e.isComposing ||
      configuring.value ||
      document.querySelector("dialog[open]")
    )
      return;
    if (e.key === "Escape" && start && dragging.value && latest) {
      const drag = start;
      e.preventDefault();
      finish(latest, true);
      if (drag.el.hasPointerCapture(drag.pid))
        drag.el.releasePointerCapture(drag.pid);
      return;
    }
    if (
      preview.value ||
      !e.ctrlKey ||
      e.altKey ||
      (e.target as HTMLElement)?.closest(
        "input,textarea,select,[contenteditable]",
      )
    )
      return;
    const keyPressed = e.key.toLowerCase();
    if (keyPressed === "z" || keyPressed === "y") {
      e.preventDefault();
      restore(e.shiftKey || keyPressed === "y");
    }
  }
  onMounted(() => window.addEventListener("keydown", keyboard));
  watch(preview, () => {
    cancelLayout();
    cancelAnimationFrame(frame);
    frame = 0;
    latest = undefined;
    start = undefined;
    dragging.value = front.value = skip = "";
    live.value = undefined;
    example.value = fresh();
    configuring.value = false;
  });
  onBeforeUnmount(() => {
    cancelLayout();
    window.removeEventListener("keydown", keyboard);
    observer?.disconnect();
    cancelAnimationFrame(frame);
    clearTimeout(suppress);
  });
  return {
    plan,
    size,
    visible,
    configuring,
    edit,
    configure,
    persist,
    custom,
    arrange,
    reset,
    height,
    geometries,
    compact,
    transform,
    dragging,
    down,
    move,
    finish,
    click,
    nudge,
    restore,
    canUndo,
    canRedo,
  };
}
