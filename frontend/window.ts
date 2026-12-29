import { getCurrentWindow } from "@tauri-apps/api/window";
import { ref, nextTick } from "vue";
import { reduced } from "./motion";

export const desktop = !!(window as any).__TAURI_INTERNALS__?.metadata
  ?.currentWindow;
function isDraggable(event: MouseEvent) {
  return (
    desktop &&
    event.button === 0 &&
    !(event.target as Element)?.closest(
      "button,input,select,textarea,a,[role=button]",
    )
  );
}
export function dragTitle(event: MouseEvent) {
  if (!isDraggable(event) || event.detail > 1) return;
  event.preventDefault();
  getCurrentWindow()
    .startDragging()
    .catch(() => {});
}
export function maximize(event: MouseEvent) {
  if (isDraggable(event))
    getCurrentWindow()
      .toggleMaximize()
      .catch(() => {});
}
const key = "neo.navigation";
export function useNavLayout() {
  const vertical = ref(false);
  try {
    vertical.value = localStorage.getItem(key) === "vertical";
  } catch {}
  function toggleLayout() {
    const swap = async () => {
      vertical.value = !vertical.value;
      try {
        localStorage.setItem(key, vertical.value ? "vertical" : "horizontal");
      } catch {}
      await nextTick();
    };
    if (!document.startViewTransition || reduced()) return swap();
    document.startViewTransition(swap);
  }
  return { vertical, toggleLayout };
}
