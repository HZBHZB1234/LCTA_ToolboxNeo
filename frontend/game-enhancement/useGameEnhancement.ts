import { computed, ref, reactive, watch, onBeforeUnmount, type Ref } from "vue";
import type { Trial } from "./practice";
import {
  call,
  defaults,
  type Options,
  type Display,
  type View,
  type Preferences,
  type Snapshot,
  type HotkeyStatus,
} from "./bridge";

export function useGameEnhancement(page: Ref<number>) {
  const view = ref<View>(),
    session = ref<Snapshot>(),
    draft = ref<Display>(defaults().display);
  const error = ref(""),
    pending = ref(false),
    saving = ref(false),
    checking = ref(false);
  const stopping = ref(false),
    stopWarning = ref("");
  /** S11 diagnostics: only reason categories and counts, never raw keys. */
  const shortcuts = reactive({ handled: 0, ignored: 0, reason: "" });
  function noteShortcut(handled: boolean, reason: string) {
    if (handled) shortcuts.handled++;
    else shortcuts.ignored++;
    shortcuts.reason = reason;
  }
  async function setHotkey(enabled: boolean) {
    if (pending.value) return;
    pending.value = true;
    error.value = "";
    try {
      const saved = await call<HotkeyStatus>("hotkey", { enabled });
      if (view.value) view.value.hotkey = saved;
    } catch (e) {
      error.value = String(e);
    } finally {
      pending.value = false;
    }
  }
  const real = computed(
    () =>
      !!session.value?.feedback ||
      (!!view.value?.real &&
        view.value.real.sessionId === session.value?.sessionId),
  );
  async function consent(enabled: boolean) {
    if (!view.value || pending.value) return;
    pending.value = true;
    error.value = "";
    try {
      const saved = await call<{ enabled: boolean; installationId: string }>(
        "real_consent",
        { enabled },
      );
      if (view.value?.preferences.installationId === saved.installationId)
        view.value.realEnabled = saved.enabled;
    } catch (e) {
      error.value = String(e);
    } finally {
      pending.value = false;
    }
  }
  const live = computed(
    () => session.value?.phase === "active" || session.value?.phase === "ready",
  );
  const canStop = computed(
    () => !!session.value && !["inert", "fault"].includes(session.value.phase),
  );
  const editable = computed(
    () => live.value && !pending.value && !stopping.value,
  );
  const dirty = computed(() => {
    const saved = view.value?.preferences.display;
    return (
      !!saved &&
      (draft.value.precise !== saved.precise ||
        draft.value.shake !== saved.shake)
    );
  });
  let read = 0,
    generation = 0,
    write: Promise<boolean> | undefined,
    stopTimer = 0,
    querying = false;
  function merge(next: Snapshot | null, allowNew = false) {
    if (!next) {
      if (canStop.value) error.value = "无法确认当前会话状态，请刷新。";
      return;
    }
    const current = session.value;
    if (current && current.sessionId !== next.sessionId && !allowNew) return;
    if (current?.sessionId === next.sessionId) {
      if (
        next.seq < current.seq ||
        next.revision < current.revision ||
        ["inert", "fault"].includes(current.phase)
      )
        return;
      if (
        (stopping.value || current.phase === "stopping") &&
        !["fault", "inert", "stopping"].includes(next.phase)
      )
        return;
    }
    session.value = next;
    stopping.value = next.phase === "stopping";
    if (!stopping.value) {
      clearTimeout(stopTimer);
      stopWarning.value = "";
    }
  }
  async function refresh(preflight = false) {
    const ticket = ++read;
    const epoch = generation;
    checking.value = true;
    try {
      const next = await call<View>(preflight ? "preflight" : "state");
      if (ticket !== read || epoch !== generation) return;
      if (!next?.preferences?.display)
        throw new Error("未收到完整的游戏增强状态");
      if (
        view.value?.preferences.installationId ===
          next.preferences.installationId &&
        view.value.preferences.configRevision > next.preferences.configRevision
      )
        next.preferences = view.value.preferences;
      if (
        !dirty.value ||
        view.value?.preferences.installationId !==
          next.preferences.installationId
      )
        draft.value = { ...next.preferences.display };
      error.value = "";
      view.value = next;
      merge(next.session, true);
    } catch (e) {
      if (ticket === read && epoch === generation) error.value = String(e);
    } finally {
      if (ticket === read) checking.value = false;
    }
  }
  async function poll() {
    if (querying || !canStop.value) return;
    querying = true;
    const epoch = generation;
    try {
      const next = await call<Snapshot | null>("session");
      if (epoch === generation) merge(next);
    } catch {
      if (epoch === generation) error.value = "会话状态暂时无法确认，请刷新。";
    } finally {
      querying = false;
    }
  }
  const timer = window.setInterval(poll, 500);
  watch(
    page,
    (n) => {
      if (n === 9) void refresh();
    },
    { immediate: true },
  );
  onBeforeUnmount(() => {
    clearInterval(timer);
    clearTimeout(stopTimer);
    generation++;
  });
  function save() {
    const p = view.value?.preferences;
    if (!p || saving.value || !dirty.value) return;
    const display = { ...draft.value };
    if (
      !Number.isInteger(display.shake) ||
      display.shake < 0 ||
      display.shake > 100
    )
      return;
    saving.value = true;
    error.value = "";
    ++read;
    checking.value = false;
    write = call<Preferences>("save", {
      installationId: p.installationId,
      expectedConfigRevision: p.configRevision,
      display,
    })
      .then((saved) => {
        if (view.value?.preferences.installationId === saved.installationId)
          view.value.preferences = saved;
        return true;
      })
      .catch((e) => {
        error.value = String(e);
        return false;
      })
      .finally(() => {
        saving.value = false;
        write = undefined;
      });
    return write;
  }
  async function request(
    name: "preview" | "pause" | "apply",
    options?: Options,
    confirmed = false,
    trial?: Trial,
  ) {
    const s = session.value;
    if (
      trial &&
      (name !== "apply" || real.value || !s?.options.selfCheck || !s.practice)
    )
      return;
    if (pending.value || (name === "preview" ? canStop.value : !editable.value))
      return;
    const epoch = ++generation;
    pending.value = true;
    error.value = "";
    const base = { sessionId: s?.sessionId, expectedRevision: s?.revision };
    const data =
      name === "preview"
        ? {}
        : name === "pause"
          ? base
          : {
              change: {
                ...base,
                options,
                confirmed,
                ...(trial ? { trial } : {}),
              },
            };
    try {
      const next = await call<Snapshot>(name, data);
      if (epoch === generation) merge(next, name === "preview");
    } catch (e) {
      if (epoch === generation) error.value = String(e);
    } finally {
      if (epoch === generation) pending.value = false;
    }
  }
  async function stop() {
    if (!canStop.value) return;
    const epoch = ++generation;
    pending.value = false;
    stopping.value = true;
    stopWarning.value = "已请求紧急关闭，等待宿主确认。";
    clearTimeout(stopTimer);
    stopTimer = window.setTimeout(() => {
      if (stopping.value)
        stopWarning.value = "急停未确认，请重试或退出工具箱。";
    }, 2500);
    try {
      const next = await call<Snapshot>("stop", {
        sessionId: session.value!.sessionId,
      });
      if (epoch === generation) merge(next);
    } catch {
      if (epoch === generation && stopping.value)
        stopWarning.value = "急停未确认，请重试或退出工具箱。";
    }
  }
  async function close() {
    if (canStop.value) void stop();
    return write ? await write : true;
  }
  return reactive({
    view,
    real,
    consent,
    session,
    draft,
    error,
    pending,
    saving,
    checking,
    dirty,
    live,
    editable,
    canStop,
    stopping,
    stopWarning,
    refresh,
    save,
    request,
    stop,
    shortcuts,
    noteShortcut,
    setHotkey,
    close,
    flush: async () => (write ? await write : true),
  });
}
export type Controller = ReturnType<typeof useGameEnhancement>;
