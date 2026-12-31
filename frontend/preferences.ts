import { onBeforeUnmount, onMounted, ref, watch, type Ref } from "vue";
import { appWindow } from "./window";
import { invoke } from "@tauri-apps/api/core";
import {
  defaultStyle,
  request,
  type Action,
  type Config,
  type Status,
} from "./bridge";

const fields = [
  "theme",
  "mode",
  "lang",
  "short",
  "cdn_on_launch",
  "cdn_auto_apply",
  "cdn_cache_hours",
  "preload",
  "bundles",
  "auto_update",
  "notice",
  "progress_window",
  "crash_logs",
  "style",
  "highlight",
  "spacing",
] as const;

export function usePreferences(
  form: Ref<Config | undefined>,
  status: Ref<Status | undefined>,
  busy: Ref<Action | undefined>,
  refresh: () => Promise<void>,
  resetProject: () => void,
  report: (message: string, bad: boolean) => void,
  beforeClose: () => Promise<void> | undefined,
) {
  let timer = 0;
  let retry = 0;
  let saving: Promise<boolean> | undefined;
  let deploying: Promise<{ deferred?: boolean }> | undefined;
  const applying = ref(false);
  const failure = ref("");
  const differs = (a: unknown, b: unknown) =>
    JSON.stringify(a) !== JSON.stringify(b);

  function changes() {
    const from = status.value?.config;
    const to = form.value;
    if (!from || !to) return {};
    return Object.fromEntries(
      fields
        .filter((key) => differs(from[key], to[key]))
        .map((key) => [key, key === "style" ? { ...to.style } : to[key]]),
    );
  }

  function schedule(delay: number) {
    clearTimeout(timer);
    clearTimeout(retry);
    timer = window.setTimeout(() => void flush(), delay);
  }

  watch(
    form,
    (value, previous) => {
      if (!value || !previous) return;
      failure.value = "";
      schedule(value.game !== status.value?.config.game ? 700 : 260);
    },
    { deep: true },
  );

  // Keep edits made during an IPC round trip. Never assign an older snapshot
  // back to the form, including when another command has updated the account.
  async function persist() {
    if (!form.value || !status.value) return true;
    const patch = changes();
    if (Object.keys(patch).length) {
      const result = await request<Pick<Status, "config" | "stylePending">>(
        "save",
        { config: patch },
      );
      const saved = result.config ?? { ...status.value.config, ...patch };
      status.value.config = {
        ...saved,
        style: { ...defaultStyle(), ...saved.style },
      };
      status.value.stylePending = result.stylePending;
      if (saved.source === "local") form.value.auto_update = false;
    }
    // An incomplete path must never prevent unrelated preferences being saved.
    const game = form.value.game;
    if (game !== status.value.config.game) {
      try {
        await request("save", { config: { game } });
      } catch (error) {
        if (form.value.game === game)
          form.value.game = status.value.config.game;
        throw error;
      }
      resetProject();
      await refresh();
    }
    return true;
  }

  async function flush(): Promise<boolean> {
    clearTimeout(timer);
    if (saving) {
      if (!(await saving)) return false;
      return flush();
    }
    saving = persist()
      .catch((error) => {
        report(String(error), true);
        return false;
      })
      .finally(() => {
        saving = undefined;
      });
    const ok = await saving;
    if (status.value?.stylePending && !applying.value) queueApply(350);
    return ok;
  }

  function queueApply(delay: number) {
    clearTimeout(retry);
    retry = window.setTimeout(async () => {
      if (!status.value?.stylePending || applying.value || failure.value)
        return;
      if (busy.value || saving || Object.keys(changes()).length)
        return queueApply(800);
      applying.value = true;
      try {
        deploying = request<{ deferred?: boolean }>("enhance");
        const result = await deploying;
        if (result.deferred) {
          queueApply(10000);
          return;
        }
        const active = status.value.active;
        await refresh();
        if (status.value.active !== active) resetProject();
        if (status.value.stylePending) queueApply(350);
      } catch (error) {
        failure.value = String(error);
        report("增强未应用，" + failure.value, true);
      } finally {
        deploying = undefined;
        applying.value = false;
      }
    }, delay);
  }
  watch(
    () => status.value?.stylePending,
    (pending) => {
      if (pending) queueApply(350);
    },
  );

  let unlisten: (() => void) | undefined;
  onMounted(async () => {
    const win = appWindow;
    if (!win) return;
    unlisten = await win.onCloseRequested(async (event) => {
      event.preventDefault();
      if (!(await flush())) return;
      await beforeClose();
      // Never interrupt a directory swap. A queued style is persisted on disk
      // and can be completed by the next launcher or desktop session.
      clearTimeout(retry);
      if (deploying) await deploying.catch(() => {});
      if (await invoke<boolean>("mirror_hide").catch(() => false)) return;
      await win.destroy();
    });
  });
  onBeforeUnmount(() => {
    unlisten?.();
    clearTimeout(timer);
    clearTimeout(retry);
  });
  return { flush, applying, failure };
}
