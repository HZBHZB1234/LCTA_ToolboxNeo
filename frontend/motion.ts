import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  onBeforeUnmount,
  onMounted,
  useTemplateRef,
  watch,
  nextTick,
  type Ref,
} from "vue";

export function reduced() {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

export async function depart(element: HTMLElement | null) {
  if (!element || reduced() || document.hidden) return;
  const animation = element.animate(
    [{ opacity: 1 }, { opacity: 0, transform: "translateY(6px) scale(.995)" }],
    { duration: 165, easing: "cubic-bezier(.4,0,.7,1)", fill: "forwards" },
  );
  // Never trap a minimized window while waiting for a compositor callback.
  await Promise.race([
    animation.finished.catch(() => {}),
    new Promise((resolve) => window.setTimeout(resolve, 245)),
  ]);
  return animation;
}

export function useDesktop(
  onDrop: () => void,
  onClose: () => void,
  notify: (message: string, failed: boolean) => void,
) {
  const listeners: (() => void)[] = [];
  let disposed = false;
  const register = (stop: () => void) =>
    disposed ? stop() : listeners.push(stop);
  onMounted(() => {
    if (!(window as any).__TAURI_INTERNALS__?.metadata?.currentWindow) return;
    const win = getCurrentWindow();
    win
      .onCloseRequested((event) => {
        event.preventDefault();
        onClose();
      })
      .then(register)
      .catch((e) => notify(String(e), true));
    win
      .listen("neo-drop", onDrop)
      .then((stop) => {
        register(stop);
        if (!disposed) onDrop();
      })
      .catch((e) => notify(String(e), true));
  });
  onBeforeUnmount(() => {
    disposed = true;
    listeners.forEach((stop) => stop());
  });
}

// Measure only on selection and layout changes. The indicator animates with
// transform, so interrupted navigation can continue from its current position.
export function useIndicator(current: Ref<number>) {
  const track = useTemplateRef<HTMLElement>("track");
  let observer: ResizeObserver | undefined;
  function align() {
    const item = track.value?.querySelector<HTMLElement>("[aria-current=page]");
    if (!item || !track.value) return;
    track.value.style.setProperty("--row", item.offsetTop + "px");
    track.value.style.setProperty("--row-size", String(item.offsetHeight));
    track.value.style.setProperty("--offset", item.offsetLeft + "px");
    track.value.style.setProperty("--length", String(item.offsetWidth));
  }
  watch(current, () => nextTick(align));
  onMounted(() => {
    observer = new ResizeObserver(align);
    if (track.value) {
      observer.observe(track.value);
      track.value
        .querySelectorAll("button")
        .forEach((b) => observer!.observe(b));
    }
    align();
  });
  onBeforeUnmount(() => observer?.disconnect());
}
