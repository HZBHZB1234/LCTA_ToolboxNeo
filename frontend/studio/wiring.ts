import {
  computed,
  ref,
  shallowRef,
  onBeforeUnmount,
  onMounted,
  type ComputedRef,
} from "vue";
import type { Profile, RouteChange } from "../bridge";
import type { CircuitCard, Point } from "./board";

type Endpoint = { id: string; node: string; bounds: DOMRect; center: Point };
type Drag = {
  pointer: number;
  from: Endpoint;
  start: Point;
  canvas: HTMLElement;
  moved: boolean;
};
const center = (box: DOMRect): Point => ({
  x: box.x + box.width / 2,
  y: box.y + box.height / 2,
});
const endpoint = (element: HTMLElement): Endpoint => {
  const bounds = element.getBoundingClientRect();
  return {
    id: element.dataset.account || "",
    node: element.dataset.node!,
    bounds,
    center: center(bounds),
  };
};

// Wiring edits are staged locally. Connecting and disconnecting never sends text,
// and only an explicit save updates the provider registry.
export function useWiring(
  accounts: ComputedRef<Profile[]>,
  commit: (change: RouteChange) => Promise<boolean>,
) {
  const active = ref(false),
    parallel = ref(false),
    saving = ref(false);
  const order = ref<string[]>([]),
    roster = shallowRef<Profile[]>([]);
  const cable = shallowRef<{
    path: string;
    target?: string;
    removing: boolean;
  }>();
  const note = ref("");
  const chosen = computed(() =>
    order.value.flatMap((id) => roster.value.filter((p) => p.id === id)),
  );
  const limit = computed(() =>
    parallel.value
      ? Math.min(
          4096,
          chosen.value.reduce((count, p) => count + p.concurrency, 0),
        )
      : (chosen.value[0]?.concurrency ?? 0),
  );
  let drag: Drag | undefined;
  let moved = "",
    timer = 0;
  function start(ids: string[], split: boolean) {
    const candidates = accounts.value.filter((p) => p.model);
    roster.value = [
      ...ids
        .map((id) => candidates.find((p) => p.id === id))
        .filter((p): p is Profile => !!p),
      ...candidates.filter((p) => !ids.includes(p.id)),
    ];
    order.value = ids.filter((id) => candidates.some((p) => p.id === id));
    parallel.value = split;
    note.value = "";
    active.value = true;
  }
  function cancelDrag() {
    cable.value = undefined;
    drag = undefined;
  }
  function close() {
    if (saving.value) return;
    active.value = false;
    cancelDrag();
    moved = "";
    clearTimeout(timer);
  }
  function toggle(id: string) {
    if (saving.value || !active.value) return;
    const account = roster.value.find((p) => p.id === id);
    if (!account) return;
    if (order.value.includes(id)) {
      order.value = order.value.filter((value) => value !== id);
      note.value = "已断开 " + account.name;
    } else {
      order.value = [...order.value, id];
      note.value = "已连接 " + account.name;
    }
  }
  function down(event: PointerEvent) {
    if (saving.value || drag || event.button !== 0 || !event.isPrimary) return;
    const element = event.currentTarget as HTMLElement;
    const canvas = element.closest<HTMLElement>(".board");
    if (!canvas) return;
    const from = endpoint(element);
    if (!from.id && from.node !== "hub") return;
    drag = {
      from,
      canvas,
      pointer: event.pointerId,
      start: { x: event.clientX, y: event.clientY },
      moved: false,
    };
    element.setPointerCapture(event.pointerId);
  }
  function target(event: PointerEvent, from: Endpoint) {
    const hover = document
      .elementFromPoint(event.clientX, event.clientY)
      ?.closest<HTMLElement>("[data-node]");
    if (!hover) return;
    if (from.id ? hover.dataset.node !== "hub" : !hover.dataset.account) return;
    return endpoint(hover);
  }
  function move(event: PointerEvent) {
    if (!drag || event.pointerId !== drag.pointer) return;
    const { from, start, canvas } = drag;
    if (
      !drag.moved &&
      Math.hypot(event.clientX - start.x, event.clientY - start.y) < 4
    )
      return;
    drag.moved = true;
    const over = target(event, from);
    const to = over?.center ?? { x: event.clientX, y: event.clientY };
    const border = canvas.getBoundingClientRect();
    const dx = to.x - from.center.x;
    const startX =
      from.center.x - border.x + (Math.sign(dx) * from.bounds.width) / 2;
    const startY = from.center.y - border.y;
    const endX =
      to.x - border.x - (Math.sign(dx) * (over?.bounds.width ?? 0)) / 2;
    const endY = to.y - border.y;
    const midX = (startX + endX) / 2;
    const path =
      "M" +
      startX +
      " " +
      startY +
      " C" +
      midX +
      " " +
      startY +
      " " +
      midX +
      " " +
      endY +
      " " +
      endX +
      " " +
      endY;
    cable.value = {
      path,
      target: over?.node,
      removing: order.value.includes(from.id || over?.id || ""),
    };
  }
  function finish(event: PointerEvent, cancel = false) {
    if (!drag || event.pointerId !== drag.pointer) return;
    if (drag.moved) {
      const over = target(event, drag.from);
      moved = drag.from.node;
      clearTimeout(timer);
      timer = window.setTimeout(() => (moved = ""), 250);
      if (over && !cancel) toggle(drag.from.id || over.id);
    }
    cancelDrag();
  }
  function click(card: CircuitCard, event: MouseEvent) {
    if (event.detail && moved === card.node) {
      moved = "";
      return;
    }
    if (card.account) toggle(card.account);
    else if (card.node === "hub")
      note.value = "将核心拖到模型上，或直接点击模型";
  }
  async function save() {
    if (saving.value || !order.value.length) return;
    const [id, ...backups] = order.value;
    saving.value = true;
    let ok = false;
    try {
      ok = await commit({
        id,
        backups,
        enabled: !!backups.length,
        parallel: parallel.value && !!backups.length,
      });
    } finally {
      saving.value = false;
    }
    if (ok) close();
    else note.value = "接线未保存，请检查账号和模型";
  }
  function escape(e: KeyboardEvent) {
    if (
      !active.value ||
      e.key !== "Escape" ||
      e.isComposing ||
      document.querySelector("dialog[open]")
    )
      return;
    e.preventDefault();
    if (drag) {
      moved = drag.from.node;
      clearTimeout(timer);
      timer = window.setTimeout(() => (moved = ""), 500);
      cancelDrag();
    } else close();
  }
  onMounted(() => window.addEventListener("keydown", escape));
  onBeforeUnmount(() => {
    window.removeEventListener("keydown", escape);
    clearTimeout(timer);
  });
  return {
    active,
    order,
    roster,
    chosen,
    parallel,
    limit,
    saving,
    cable,
    note,
    start,
    close,
    down,
    move,
    finish,
    click,
    save,
  };
}
