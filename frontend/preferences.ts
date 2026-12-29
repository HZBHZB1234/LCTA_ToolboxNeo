import { computed, onBeforeUnmount, ref, watch, type Ref } from "vue";
import {
  defaultStyle,
  request,
  type Action,
  type Config,
  type Status,
} from "./bridge";

const fields = [
  "theme",
  "translation_canvas",
  "command_palette",
  "mode",
  "lang",
  "short",
  "optimize_cdn",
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
  hasDrafts: () => boolean,
  report: (message: string, bad: boolean) => void,
) {
  let timer = 0;
  let retry = 0;
  let saving: Promise<boolean> | undefined;
  let deploying: Promise<void> | undefined;
  const writing = ref(false);
  const switchingGame = ref(false);
  let revision = 0;
  const dirty = computed(
    () =>
      !!form.value &&
      !!status.value &&
      (form.value.game !== status.value.config.game ||
        Object.keys(changes()).length > 0),
  );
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
      revision++;
      failure.value = "";
      schedule(value.game !== status.value?.config.game ? 700 : 260);
    },
    { deep: true, flush: "sync" },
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
      const saved = { ...status.value.config, ...patch, ...result?.config };
      saved.style = { ...defaultStyle(), ...saved.style };
      status.value = {
        ...status.value,
        config: saved,
        stylePending: result?.stylePending ?? status.value.stylePending,
      };
      // Accept normalized values only if the corresponding field is still untouched.
      // For example, the backend turns off automatic updates for local packages.
      for (const key of fields) {
        if (
          key in patch &&
          !differs(form.value[key], patch[key]) &&
          differs(saved[key], patch[key])
        ) {
          Object.assign(form.value, {
            [key]: key === "style" ? { ...saved.style } : saved[key],
          });
        }
      }
      if (saved.source === "local") form.value.auto_update = false;
    }
    // An incomplete path must never prevent unrelated preferences being saved.
    const game = form.value.game;
    if (game !== status.value.config.game) {
      try {
        if (hasDrafts())
          throw new Error("请先保存未完成的译稿，再更换游戏目录");
        switchingGame.value = true;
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
    if (saving) return saving;
    if (!dirty.value) {
      if (status.value?.stylePending && !applying.value) queueApply(350);
      return true;
    }
    writing.value = true;
    // One writer drains edits made during a save. A differing server snapshot
    // on its own must never trigger an endless sequence of writes.
    const drain = async () => {
      let submitted;
      do {
        submitted = revision;
        await persist();
      } while (submitted !== revision && dirty.value);
      return true;
    };
    saving = drain()
      .catch((error) => {
        report(String(error), true);
        return false;
      })
      .finally(() => {
        saving = undefined;
        writing.value = false;
        switchingGame.value = false;
      });
    const ok = await saving;
    clearTimeout(timer);
    if (status.value?.stylePending && !applying.value) queueApply(350);
    return ok;
  }

  async function apply() {
    applying.value = true;
    try {
      const result = await request<{ deferred?: boolean }>("enhance");
      if (result.deferred) {
        queueApply(10000);
        return;
      }
      const active = status.value?.active;
      await refresh();
      if (status.value?.active !== active && !hasDrafts()) resetProject();
      if (status.value?.stylePending) queueApply(350);
    } catch (error) {
      failure.value = String(error);
      report("增强未应用，" + failure.value, true);
    } finally {
      applying.value = false;
      deploying = undefined;
    }
  }

  function queueApply(delay: number) {
    clearTimeout(retry);
    retry = window.setTimeout(() => {
      if (!status.value?.stylePending || applying.value || failure.value)
        return;
      if (hasDrafts()) return;
      if (busy.value || saving || dirty.value) return queueApply(800);
      deploying = apply();
    }, delay);
  }
  watch(
    () => status.value?.stylePending,
    (pending) => {
      if (pending) queueApply(350);
    },
  );
  watch(hasDrafts, (value) => {
    if (!value && status.value?.stylePending) queueApply(350);
  });

  // App owns close requests so there is only one draft guard for the X and Alt+F4.
  async function settle() {
    if (!(await flush())) return false;
    clearTimeout(retry);
    if (deploying) await deploying;
    clearTimeout(retry);
    return true;
  }
  onBeforeUnmount(() => {
    clearTimeout(timer);
    clearTimeout(retry);
  });
  return { flush, settle, applying, switchingGame, failure, writing, dirty };
}
