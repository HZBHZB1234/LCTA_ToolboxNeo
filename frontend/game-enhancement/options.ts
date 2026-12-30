import { toRaw } from "vue";
import type {
  Action,
  CommandError,
  DomainId,
  FeatureId,
  FieldError,
  HiddenGroups,
  Mod,
  Mode,
  Options,
  OptionsDraft,
  Page,
  Receipt,
  Setting,
  Target,
} from "./bridge";

export const hiddenLabels: Record<keyof HiddenGroups, string> = {
  hud: "战斗界面",
  status: "状态",
  clash: "拼点",
  total_damage: "总伤害",
  presentation_frame: "演出边框",
};
export const modeLabels = { off: "关", auto: "自动", manual: "手动" };
export const recordLabels: Record<DomainId, string> = {
  "X02-in": "输入统计",
  "X02-battle": "战斗记录",
  "X02-settle": "镜牢结算",
  "X02-stage": "关卡、剧情与铁道结算",
  "X02-rpg": "RPG 存档",
  "X02-other": "其他上报数据",
};
export const safetyHint = "更改计数和时间可能影响游戏记录。";
export const recordWarning =
  "开启后会改动提交给游戏服务的记录，可能影响账号和存档。";

const reasons: Record<string, string> = {
  target_missing: "未找到目标，请重新选择。",
  invalid_target: "目标已失效，请重新选择。",
  unavailable: "此功能暂时不可用。",
  hook_conflict: "与其他功能冲突，暂时无法启用。",
  not_ready: "请等游戏连接成功后重试。",
  session_busy: "游戏暂时没有响应，请刷新后重试。",
  session_stopped: "已断开连接，请重新连接游戏。",
  restore_failed: "部分设置未能还原，请重启游戏。",
  restore_incomplete: "上次还原未完成，请重启游戏。",
  request_timeout: "游戏响应超时，请刷新状态。",
  stop_timeout: "还原超时，请重启游戏以恢复原设置。",
  native_missing: "缺少增强组件，请重新安装工具箱。",
  native_invalid: "增强组件已损坏，请重新安装工具箱。",
  validation: "请检查标记的设置，再重试。",
  storage: "无法读写设置，请检查磁盘空间和文件权限。",
  config: "无法读取游戏目录，请检查设置。",
  invalid_directory: "游戏目录无效，请在设置中重新选择。",
  installation_changed: "游戏目录已变更，请核对目录后重新允许连接。",
  grant_cancelled: "已取消连接。",
  attach_cancelled: "已取消连接。",
  process_check: "无法确认游戏是否在运行，请刷新后重试。",
  lethe_protocol: "当前工具箱不支持此版本的 PortableLethe，请检查更新。",
  lethe_installation: "请检查 PortableLethe 的安装和配置，然后重启游戏。",
  lethe_check: "无法确认 PortableLethe 是否就绪，请检查访问权限。",
  assembly_read: "无法读取游戏文件，请检查游戏目录。",
  module_check: "无法读取游戏状态，请刷新后重试。",
  hotkey_thread: "无法启用全局快捷键，请使用紧急关闭按钮。",
  pipe_closed: "与游戏的连接已中断。",
  heartbeat_timeout: "游戏长时间未响应，请刷新状态。",
  pipe_timeout: "游戏响应超时，请刷新状态。",
  attach_timeout: "连接超时，请等游戏启动后重试。",
  init_timeout: "连接超时，请等游戏启动后重试。",
  runtime_failed: "连接失败，请重启游戏后再试。",
};
export function reason(code: string) {
  if (
    /^(class_|method_|field_|structural_|abi_|instance_type|unsupported|version_mismatch)/.test(
      code,
    )
  )
    return "当前游戏版本暂不支持此功能。";
  return Object.hasOwn(reasons, code)
    ? reasons[code]
    : "操作失败，请刷新后重试。";
}
export function errorText(error: CommandError) {
  if (error.fields.some((f) => f.field === "generation"))
    return "游戏状态已变化，请重新确认。";
  return reason(error.code);
}
// Only display known validation messages. Other backend messages can contain
// paths, internal identifiers or serialized parameters.
export function fieldMessage({ message }: FieldError) {
  return /^(请输入 -?\d+ 至 -?\d+ 之间的整数|倍率超出范围|暂不支持护甲层，请选择自动或生命结算)$/.test(
    message,
  )
    ? message
    : "请检查此项的取值。";
}
export function localError(code: string): CommandError {
  return { code, fields: [], message: "", status: null };
}
export function commandError(e: unknown): CommandError {
  if (
    e &&
    typeof e === "object" &&
    "code" in e &&
    "fields" in e &&
    "message" in e
  )
    return e as CommandError;
  return { code: "invoke", message: String(e), fields: [], status: null };
}
export function targetLabel(t: Target) {
  if (t === "team") return "全体我方";
  return "ally" in t ? `我方第 ${t.ally + 1} 位` : `敌方第 ${t.enemy + 1} 位`;
}
export function actionDescription(
  item: Extract<Mod, { kind: "action" }>,
  action: Action,
) {
  const params = new Map(Object.entries(action));
  return (
    [
      "target" in action ? targetLabel(action.target) : "",
      ...item.params.map(
        (p) =>
          p.title +
          " " +
          (params.get(p.key) === "" ? "（清空全部）" : params.get(p.key)),
      ),
    ]
      .filter(Boolean)
      .join(" · ") || "执行一次"
  );
}
export function enabled(item: Mod, options: Options) {
  switch (item.kind) {
    case "action":
      return false;
    case "number":
      return options.mods[item.id].enabled;
    case "select":
      return options.mods[item.id] !== item.default;
    case "switch":
      return options.mods[item.id];
  }
}
type OptionValue =
  | boolean
  | number
  | null
  | HiddenGroups
  | Mode
  | { enabled: boolean; value: number };
function describe(value: OptionValue, setting?: Setting) {
  if (value === null) return "关闭";
  if (typeof value === "boolean") return value ? "开启" : "关闭";
  if (typeof value === "number")
    return setting?.kind === "select"
      ? (setting.choices.find((c) => c.value === value)?.title ?? String(value))
      : value + "%";
  // Number inputs can temporarily be empty while the user is typing.
  if (typeof value !== "object") return "未填写";
  if ("enabled" in value)
    return (
      (value.enabled ? "开启 " : "关闭，保留 ") +
      value.value +
      (setting?.kind === "number" ? (setting.unit ?? "") : "")
    );
  if ("mode" in value)
    return value.mode === "manual"
      ? `手动 · 计数 ${value.counts.join(" / ")} · 窗口 ${value.window_ms} ms · 抖动 ${value.jitter_ms} ms`
      : modeLabels[value.mode];
  return (
    (Object.keys(hiddenLabels) as (keyof HiddenGroups)[])
      .filter((k) => value[k])
      .map((k) => hiddenLabels[k])
      .join("、") || "全部显示"
  );
}

export type Change = {
  id: FeatureId;
  title: string;
  detail: string;
  risk: string;
};
export type RowInfo = {
  saved?: string;
  active?: string;
  receipt?: Receipt;
  errors: string[];
};

// X01 and E07 can arrive in a different key order than the edited values.
function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const entries = Object.entries(a);
  return (
    entries.length === Object.keys(b).length &&
    entries.every(
      ([key, value]) =>
        Object.hasOwn(b, key) && sameValue(value, Reflect.get(b, key)),
    )
  );
}

export function compare(page: Page, draft: Options, baseline: Options) {
  const changes: Change[] = [];
  const patch: OptionsDraft = {};
  const previous = new Map<FeatureId, string>();

  function group<T extends Record<keyof T, OptionValue>>(
    current: T,
    original: T,
  ) {
    const delta: Partial<T> = {};
    function add<K extends keyof T & FeatureId>(
      id: K,
      title: string,
      risk: string,
      setting?: Setting,
    ) {
      if (sameValue(current[id], original[id])) return;
      // Freeze this review's values, including nested flags and explicit nulls.
      delta[id] = structuredClone(toRaw(current[id]));
      const before = describe(original[id], setting);
      previous.set(id, before);
      changes.push({
        id,
        title,
        risk,
        detail: before + " → " + describe(current[id], setting),
      });
    }
    return { delta, add };
  }
  const display = group(draft.display, baseline.display);
  const mods = group(draft.mods, baseline.mods);
  const security = group(draft.security, baseline.security);
  for (const item of page.enhancements)
    display.add(item.id, item.title, item.description);
  for (const item of page.mods) {
    if (item.kind === "action") continue;
    mods.add(item.id, item.title, item.risk, item);
  }
  security.add("X01", "计数模式", safetyHint);
  for (const item of page.security.domains)
    security.add(item.id, recordLabels[item.id], "");
  if (Object.keys(display.delta).length) patch.display = display.delta;
  if (Object.keys(mods.delta).length) patch.mods = mods.delta;
  if (Object.keys(security.delta).length) patch.security = security.delta;
  return { patch, changes, previous };
}

export function validate(mods: Mod[], draft: Options) {
  const invalid: FieldError[] = [];
  function check(
    field: string,
    value: number,
    min: number,
    max: number,
    step = 1,
  ) {
    if (
      !Number.isInteger(value) ||
      value < min ||
      value > max ||
      (value - min) % step !== 0
    )
      invalid.push({
        field,
        message:
          `请输入 ${min} 至 ${max} 之间的整数` +
          (step > 1 ? "，步长 " + step : ""),
      });
  }
  for (const item of mods) {
    if (item.kind === "number")
      check(
        "mods." + item.id + ".value",
        draft.mods[item.id].value,
        item.min,
        item.max,
        item.step,
      );
  }
  check("display.E02", draft.display.E02, 0, 100);
  if (draft.display.E04 !== null) {
    check("display.E04", draft.display.E04, 0, 150);
    if (draft.display.E03)
      invalid.push({
        field: "display.E04",
        message: "请先关闭锁定技能镜头或技能镜头缩放。",
      });
  }
  const mode = draft.security.X01;
  if (mode.mode === "manual") {
    mode.counts.forEach((n, i) =>
      check("security.X01.counts[" + i + "]", n, 0, 4294967295),
    );
    check("security.X01.window_ms", mode.window_ms, 0, 4294967295);
    check("security.X01.jitter_ms", mode.jitter_ms, 0, 4294967295);
  }
  return invalid;
}
