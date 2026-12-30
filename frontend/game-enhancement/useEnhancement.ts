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
  const responded = ref(0),
    ignored = ref(0);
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
    if (pollError.value) return "状态刷新失败，请刷新后再试。";
    if (page.value?.session.phase === "paused")
      return "会话已暂停，请恢复后再应用。";
    return active.value && page.value?.realEnabled
      ? ""
      : "尚未连接游戏，连接后才能应用和执行动作。";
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
  function row(id: FeatureId): RowInfo {
    const fields = [...invalid.value, ...errors.value.flatMap((e) => e.fields)];
    const messages = fields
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
    note.value = "草稿已重置为已保存值，当前会话未改变。";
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
      note.value = "会话或目标已变化，请重新核对后再确认。";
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
          note.value = "状态读取失败，本次应用已取消。";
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
    note.value = "";
    try {
      const next = await command(token);
      if (token !== epoch) return;
      receive(next, operation);
      const receipt = action && next.session.feedback.receipts[action];
      if (action)
        note.value =
          action +
          " · " +
          (receipt?.error
            ? reason(receipt.error)
            : receipt
              ? "已收到动作回执"
              : "已提交，请查看动作回执。");
      else if (operation === "应用")
        note.value = "已提交本次应用，请核对会话与各项回执。";
      else if (operation === "保存") note.value = "已保存，当前会话未改变。";
      else if (operation === "急停")
        note.value = next.session.stopErrors.length
          ? "急停出现错误，请查看停止错误。"
          : "已请求紧急关闭，请检查还原回执。";
      else if (operation === "热键" && next.hotkey.reason)
        note.value = next.hotkey.reason;
      else note.value = operation + "完成";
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
      if (token !== epoch || !visible) throw new Error("已取消授权");
      receive(checked);
      const { gameDir, gameValid } = checked.environment;
      if (!gameValid || !gameDir)
        throw new Error("游戏目录无效，请在设置中检查游戏目录。");
      if (gameDir !== dir)
        throw new Error("游戏目录已变更，请核对目录并重新开启许可。");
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
      ignored.value++;
      return;
    }
    e.preventDefault();
    responded.value++;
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
    responded,
    ignored,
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
