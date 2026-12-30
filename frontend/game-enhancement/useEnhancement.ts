import {
  computed,
  onActivated,
  onBeforeUnmount,
  onDeactivated,
  ref,
  shallowRef,
} from "vue";
import {
  enhancement,
  type Action,
  type ActionItem,
  type ApplyRequest,
  type CommandError,
  type FeatureId,
  type Options,
  type Page,
} from "./bridge";
import {
  actionDescription,
  commandError,
  compare,
  errorText,
  fieldMessage,
  localError,
  reason,
  validate,
  type Change,
  type RowInfo,
} from "./options";

type Review =
  | { kind: "clear" }
  | { kind: "apply"; request: ApplyRequest; changes: Change[] };
type Operation =
  | "许可"
  | "预检"
  | "热键"
  | "暂停"
  | "恢复"
  | "保存"
  | "应用"
  | "清除"
  | "急停";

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
  let noticeTimer = 0;
  function notify(message: string) {
    window.clearTimeout(noticeTimer);
    note.value = message;
    if (message) noticeTimer = window.setTimeout(() => (note.value = ""), 4000);
  }
  let timer = 0,
    visible = false,
    epoch = 0,
    polling = false;

  const active = computed(() => {
    const session = page.value?.session;
    return session &&
      (session.phase === "connected" || session.phase === "paused")
      ? session.active
      : null;
  });
  const blocked = computed(() => {
    if (pollError.value) return "请刷新后重试";
    if (page.value?.session.phase === "paused") return "恢复后可应用";
    return active.value && page.value?.realEnabled ? "" : "连接游戏后可应用";
  });
  const unsaved = computed(
    () =>
      page.value &&
      draft.value &&
      compare(page.value, draft.value, page.value.saved),
  );
  const unapplied = computed(
    () =>
      page.value &&
      draft.value &&
      active.value &&
      compare(page.value, draft.value, active.value.options),
  );
  const invalid = computed(() =>
    page.value && draft.value ? validate(page.value.mods, draft.value) : [],
  );
  const errors = computed(() => {
    const p = page.value;
    return [
      pollError.value,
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
      saved: unsaved.value?.previous.get(id),
      active: unapplied.value?.previous.get(id),
      receipt: page.value?.session.feedback.receipts[id],
      errors: [...new Set(messages)],
    };
  }

  function reset() {
    if (!page.value) return;
    draft.value = structuredClone(page.value.saved);
    failure.value = undefined;
    notify("");
  }
  function receive(next: Page, operation?: Operation) {
    const previous = page.value;
    const pending = review.value;
    if (
      pending?.kind === "apply" &&
      (next.session.phase !== "connected" ||
        !next.realEnabled ||
        next.session.active?.generation !== pending.request.generation - 1 ||
        previous?.environment.gamePid !== next.environment.gamePid ||
        (pending.request.actions.some((a) => "target" in a) &&
          (previous?.session.feedback.targets.allies !==
            next.session.feedback.targets.allies ||
            previous?.session.feedback.targets.enemies !==
              next.session.feedback.targets.enemies)))
    ) {
      review.value = undefined;
      notify("游戏状态或目标已变化，请重新确认。");
    }
    if (
      !draft.value ||
      (!unsaved.value?.changes.length &&
        previous &&
        JSON.stringify(previous.saved) !== JSON.stringify(next.saved))
    ) {
      draft.value = structuredClone(next.saved);
    }
    if (operation === "急停")
      draft.value.mods = structuredClone(next.saved.mods);
    if (operation === "清除" || operation === "急停")
      draft.value.security = structuredClone(next.saved.security);
    page.value = next;
    pollError.value = undefined;
  }

  async function poll() {
    if (!visible || busy.value || polling) return;
    polling = true;
    const before = epoch;
    try {
      const next = await enhancement.state();
      if (visible && before === epoch) receive(next);
    } catch (e) {
      if (visible && before === epoch) {
        pollError.value = commandError(e);
        if (review.value?.kind === "apply") {
          review.value = undefined;
          notify("无法读取游戏状态，已取消应用。");
        }
      }
    } finally {
      if (before === epoch) polling = false;
    }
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
              ? " · " + reason(receipt.error)
              : receipt
                ? "已执行"
                : "已提交"),
        );
      } else if (operation === "清除") notify("已清除安全设置");
      else if (operation === "预检") notify("已刷新状态");
    } catch (e) {
      if (token === epoch)
        failure.value = { operation, error: commandError(e), action };
    } finally {
      if (token === epoch) {
        busy.value = undefined;
        void poll();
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
  function save() {
    const delta = unsaved.value;
    if (!delta?.changes.length || invalid.value.length) return;
    return run("保存", () => enhancement.save({ draft: delta.patch }));
  }
  function submit(request: ApplyRequest) {
    if (
      blocked.value ||
      !active.value ||
      active.value.generation + 1 !== request.generation
    )
      return;
    return run(
      "应用",
      () => enhancement.apply(request),
      request.actions[0]?.id,
    );
  }
  function apply(oneShot?: { item: ActionItem; action: Action }) {
    const delta = unapplied.value;
    if (busy.value || blocked.value || !active.value || !delta) return;
    if (!oneShot && (!delta.changes.length || invalid.value.length)) return;
    const request: ApplyRequest = {
      generation: active.value.generation + 1,
      confirmed: false,
      draft: oneShot ? {} : delta.patch,
      actions: oneShot ? [oneShot.action] : [],
    };
    if (!oneShot && !request.draft.mods && !request.draft.security)
      return submit(request);
    const changes = oneShot
      ? [
          {
            id: oneShot.item.id,
            title: oneShot.item.title,
            risk: oneShot.item.risk,
            detail: actionDescription(oneShot.item, oneShot.action),
          },
        ]
      : delta.changes;
    review.value = { kind: "apply", request, changes };
  }
  function confirm() {
    const pending = review.value;
    review.value = undefined;
    if (pending?.kind === "clear") return run("清除", enhancement.clearSafety);
    if (pending?.kind === "apply")
      return submit({ ...pending.request, confirmed: true });
  }
  function stop() {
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
    timer = window.setInterval(poll, 2000);
    window.addEventListener("keydown", shortcut);
  });
  function deactivate() {
    visible = false;
    if (polling) {
      epoch++;
      polling = false;
    }
    window.clearInterval(timer);
    notify("");
    window.removeEventListener("keydown", shortcut);
    review.value = undefined;
  }
  onDeactivated(deactivate);
  onBeforeUnmount(deactivate);
  return {
    page,
    draft,
    busy,
    review,
    note,
    failure,
    errors,
    active,
    blocked,
    unsaved,
    unapplied,
    invalid,
    row,
    refresh,
    consent,
    reset,
    save,
    apply,
    confirm,
    stop,
    pause: (paused: boolean) =>
      run(paused ? "暂停" : "恢复", () => enhancement.pause(paused)),
    hotkey: (enabled: boolean) =>
      run("热键", () => enhancement.hotkey(enabled)),
  };
}
