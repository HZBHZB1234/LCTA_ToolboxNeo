import { getCurrentWindow } from "@tauri-apps/api/window";
import { ref, nextTick } from "vue";
import { reduced } from "./motion";

export const appWindow = (window as any).__TAURI_INTERNALS__?.metadata
  ?.currentWindow
  ? getCurrentWindow()
  : undefined;
export const desktop = !!appWindow;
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
