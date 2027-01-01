import {
  computed,
  onActivated,
  onBeforeUnmount,
  onDeactivated,
  ref,
  shallowRef,
  watch,
} from "vue";
import {
  enhancement,
  type Action,
  type ActionItem,
  type CommandError,
  type FeatureId,
  type Options,
  type OptionsDraft,
  type Page,
} from "./bridge";
import {
  actionDescription,
  commandError,
  difference,
  errorText,
  fieldMessage,
  localError,
  overlay,
  patchWhere,
  reason,
  snapshot,
  validate,
  type RowInfo,
} from "./options";

type Review =
  | { kind: "clear" }
  | { kind: "action"; item: ActionItem; action: Action; detail: string };
type Operation =
  | "许可"
  | "预检"
  | "热键"
  | "暂停"
  | "恢复"
  | "同步"
  | "执行"
  | "清除"
  | "急停";

function hasChanges(patch: OptionsDraft) {
  return !!(patch.display || patch.mods || patch.security);
}

export function useEnhancement() {
  const page = shallowRef<Page>();
  const draft = ref<Options>();
  const busy = ref<Operation>();
  const review = shallowRef<Review>();
  const note = ref("");
  const failure = ref<{
    operation: Operation;
    error: CommandError;
    action?: Action["id"];
  }>();
  const pollError = ref<CommandError>();
  const syncError = ref<CommandError>();
  const edits = shallowRef<OptionsDraft>({});
  let noticeTimer = 0;
  function notify(message: string) {
    window.clearTimeout(noticeTimer);
    note.value = message;
    if (message) noticeTimer = window.setTimeout(() => (note.value = ""), 4000);
  }
  let timer = 0,
    delay = 0,
    visible = false,
    epoch = 0,
    polling = false;

  const blocked = computed(() => {
    if (pollError.value) return "请刷新后重试";
    if (page.value?.session.phase === "paused") return "恢复后可执行";
    return page.value?.session.phase === "connected" &&
      page.value.realEnabled &&
      page.value.session.active
      ? ""
      : "连接游戏后可执行";
  });
  const invalid = computed(() =>
    page.value && draft.value ? validate(page.value.mods, draft.value) : [],
  );
  const errors = computed(() => {
    const p = page.value;
    return [
      pollError.value,
      syncError.value,
      failure.value?.error,
      ...(p?.errors ?? []),
      ...(p?.environment.errors ?? []),
      p?.session.error,
      ...(p?.session.stopErrors ?? []),
    ].filter((e): e is CommandError => !!e);
  });
  const fields = computed(() => [
    ...invalid.value,
    ...errors.value.flatMap((e) =>
      e.fields.map((f) => ({ field: f.field, message: fieldMessage(f) })),
    ),
  ]);
  function row(id: FeatureId): RowInfo {
    const messages = fields.value
      .filter(
        (f) =>
          f.field.split(".")[1] === id ||
          (f.field.startsWith("actions[0]") && failure.value?.action === id),
      )
      .map((f) => f.message);
    if (failure.value?.action === id)
      messages.push(errorText(failure.value.error));
    return {
      receipt: page.value?.session.feedback.receipts[id],
      errors: [...new Set(messages)],
    };
  }

  // Show the real session when connected. Restoring a snapshot never counts
  // as a user edit, even when old preferences differ from the running game.
  function model(p: Page) {
    return overlay(p.session.active?.options ?? p.saved, edits.value);
  }
  function cancelDelay() {
    window.clearTimeout(delay);
    delay = 0;
  }
  function discard() {
    cancelDelay();
    edits.value = {};
    syncError.value = undefined;
    if (page.value) draft.value = snapshot(model(page.value));
  }
  watch(
    draft,
    (value, previous) => {
      if (!value || value !== previous || !page.value) return;
      const next = snapshot(value);
      const patch = difference(next, model(page.value));
      if (!hasChanges(patch)) return;
      // Camera modes are one control backed by two mutually exclusive fields.
      if (patch.display && ("E03" in patch.display || "E04" in patch.display)) {
        patch.display.E03 = next.display.E03;
        patch.display.E04 = next.display.E04;
      }
      edits.value = overlay(edits.value, patch);
      syncError.value = undefined;
      notify("");
      cancelDelay();
      if (
        document.activeElement?.matches(
          'input[type="number"],input[type="range"]',
        )
      ) {
        delay = window.setTimeout(flush, 180);
      } else flush();
    },
    { deep: true },
  );

  function receive(next: Page, operation?: Operation) {
    const previous = page.value;
    const reset =
      operation === "急停" ||
      (previous &&
        (previous.revocation !== next.revocation ||
          previous.environment.gameDir !== next.environment.gameDir ||
          previous.hotkey.lastTriggeredAt !== next.hotkey.lastTriggeredAt ||
          (previous.session.phase !== "stopped" &&
            next.session.phase === "stopped")));
    const pending = review.value;
    if (
      reset ||
      (pending?.kind === "action" &&
        (next.session.phase !== "connected" ||
          !next.realEnabled ||
          next.session.active?.generation !==
            previous?.session.active?.generation ||
          previous?.environment.gamePid !== next.environment.gamePid ||
          ("target" in pending.action &&
            (previous?.session.feedback.targets.allies !==
              next.session.feedback.targets.allies ||
              previous?.session.feedback.targets.enemies !==
                next.session.feedback.targets.enemies))))
    ) {
      review.value = undefined;
      if (pending) notify("游戏状态或目标已变化，请重新确认。");
    }
    if (reset) {
      cancelDelay();
      edits.value = {};
      syncError.value = undefined;
    } else if (operation === "清除") {
      const { display, mods } = edits.value;
      edits.value = { display, mods };
      syncError.value = undefined;
    } else if (next.session.active && next.session.phase === "connected") {
      // Keep newer input if a request completed while the user was editing.
      edits.value = overlay(
        difference(edits.value, next.saved),
        difference(edits.value, next.session.active.options),
      );
    }
    page.value = next;
    const updated = model(next);
    if (!draft.value || hasChanges(difference(updated, draft.value)))
      draft.value = snapshot(updated);
    pollError.value = undefined;
  }

  async function poll() {
    if (busy.value || polling || (!visible && !waiting.value)) return;
    polling = true;
    const before = epoch;
    try {
      const next = await enhancement.state();
      if (before === epoch) {
        receive(next);
        pump();
      }
    } catch (e) {
      if (before === epoch) {
        pollError.value = commandError(e);
        if (review.value?.kind === "action") {
          review.value = undefined;
          notify("无法读取游戏状态，已取消执行。");
        }
      }
    } finally {
      if (before === epoch) polling = false;
    }
  }
  const valid = computed(() => {
    const excluded = new Set(invalid.value.map((f) => f.field.split(".")[1]));
    if (excluded.has("E04")) excluded.add("E03");
    return patchWhere(edits.value, (id) => !excluded.has(id));
  });
  const waiting = computed(
    () =>
      !!page.value?.realEnabled &&
      !!blocked.value &&
      hasChanges(valid.value) &&
      !syncError.value,
  );

  // Serialize IPC. Each pass computes a fresh sparse patch from the last
  // acknowledgement, never replaying an action or a rejected request on poll.
  let syncing: Promise<void> | undefined;
  function flush() {
    cancelDelay();
    pump();
  }
  async function beforeClose() {
    review.value = undefined;
    flush();
    // A save can enqueue its apply, or a new edit can replace the pending value.
    while (syncing) await syncing;
  }
  function pump() {
    const p = page.value;
    if (
      !p ||
      delay ||
      busy.value ||
      review.value ||
      syncError.value ||
      !hasChanges(valid.value)
    )
      return;
    const save = difference(valid.value, p.saved);
    if (hasChanges(save)) {
      syncing = run("同步", () =>
        enhancement.save({
          draft: save,
          revocation: p.revocation,
          gameDir: p.environment.gameDir,
        }),
      );
      return;
    }
    const active = p.session.active;
    if (blocked.value || !active) return;
    const patch = difference(valid.value, active.options);
    if (!hasChanges(patch)) return;
    syncing = run("同步", () =>
      enhancement.apply({
        generation: active.generation + 1,
        confirmed: !!(patch.mods || patch.security),
        draft: patch,
        actions: [],
      }),
    );
  }
  function retry() {
    syncError.value = undefined;
    flush();
  }
  // An emergency stop preempts other commands, including a pending preflight.
  // Older replies must never restore stale session state or finish a grant.
  async function run(
    operation: Operation,
    command: (token: number) => Promise<Page>,
    action?: Action["id"],
  ) {
    if (busy.value === "急停" || (busy.value && operation !== "急停")) return;
    const token = ++epoch;
    polling = false;
    busy.value = operation;
    review.value = undefined;
    failure.value = undefined;
    notify("");
    try {
      const next = await command(token);
      if (token !== epoch) return;
      receive(next, operation);
      const receipt = action && next.session.feedback.receipts[action];
      if (action) {
        const title =
          next.mods.find((item) => item.id === action)?.title ?? "操作";
        notify(
          title +
            (receipt?.error
              ? " · " + reason(receipt.error) + "（" + receipt.error + "）"
              : receipt
                ? "已执行"
                : "已提交"),
        );
      } else if (operation === "清除") notify("已清除安全设置");
      else if (operation === "预检") notify("已刷新状态");
    } catch (e) {
      if (token !== epoch) return;
      const error = commandError(e);
      if (operation === "同步") syncError.value = error;
      else failure.value = { operation, error, action };
    } finally {
      if (token === epoch) {
        busy.value = undefined;
        if (operation === "同步") syncing = undefined;
        if (operation === "同步" && syncError.value) void poll();
        else pump();
      }
    }
  }
  function refresh() {
    return run("预检", enhancement.preflight);
  }
  function consent(enabled: boolean) {
    const dir = page.value?.environment.gameDir;
    return run("许可", async (token) => {
      if (!enabled) return enhancement.save({ realEnabled: false });
      const checked = await enhancement.preflight();
      if (token !== epoch || !visible) throw localError("grant_cancelled");
      receive(checked);
      const { gameDir, gameValid } = checked.environment;
      if (!gameValid || !gameDir) throw localError("invalid_directory");
      if (gameDir !== dir) throw localError("installation_changed");
      return enhancement.save({ realEnabled: true, gameDir });
    });
  }
  function execute({ item, action }: { item: ActionItem; action: Action }) {
    if (busy.value || blocked.value) return;
    review.value = {
      kind: "action",
      item,
      action,
      detail: actionDescription(item, action),
    };
  }
  function confirm() {
    const pending = review.value;
    review.value = undefined;
    if (pending?.kind === "clear") return run("清除", enhancement.clearSafety);
    const active = page.value?.session.active;
    if (pending?.kind !== "action" || blocked.value || !active) return;
    return run(
      "执行",
      () =>
        enhancement.apply({
          generation: active.generation + 1,
          draft: {},
          confirmed: true,
          actions: [pending.action],
        }),
      pending.action.id,
    );
  }
  watch(review, (value) => {
    if (!value) pump();
  });
  function stop() {
    syncing = undefined;
    discard();
    return run("急停", enhancement.stop);
  }
  function shortcut(e: KeyboardEvent) {
    if (
      e.key !== "Backspace" ||
      !e.ctrlKey ||
      !e.altKey ||
      e.shiftKey ||
      e.metaKey
    )
      return;
    if (
      review.value ||
      document.querySelector('[role="dialog"],dialog[open]') ||
      document.activeElement?.closest(
        'input,textarea,select,[contenteditable="true"]',
      ) ||
      e.repeat ||
      busy.value === "急停"
    ) {
      return;
    }
    e.preventDefault();
    void stop();
  }
  onActivated(() => {
    visible = true;
    void poll();
    if (!timer) timer = window.setInterval(poll, 2000);
    window.addEventListener("keydown", shortcut);
  });
  function deactivate() {
    visible = false;
    notify("");
    window.removeEventListener("keydown", shortcut);
    review.value = undefined;
    flush();
  }
  onDeactivated(deactivate);
  onBeforeUnmount(() => {
    deactivate();
    window.clearInterval(timer);
  });
  return {
    page,
    draft,
    busy,
    review,
    note,
    failure,
    errors,
    blocked,
    syncError,
    beforeClose,
    retry,
    invalid,
    row,
    refresh,
    consent,
    execute,
    confirm,
    stop,
    pause: (paused: boolean) =>
      run(paused ? "暂停" : "恢复", () => enhancement.pause(paused)),
    hotkey: (enabled: boolean) =>
      run("热键", () => enhancement.hotkey(enabled)),
  };
}
