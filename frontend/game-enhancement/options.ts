import { toRaw } from "vue";
import type {
  Action,
  CommandError,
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
export const safetyHint =
  "更改计数与时间参数可能影响游戏记录，无法保证消除账号风险。";

const reasons: Record<string, string> = {
  class_not_found: "未找到类",
  method_not_found: "未找到方法",
  field_not_found: "未找到字段",
  class_ambiguous: "匹配到多个类",
  method_ambiguous: "匹配到多个方法",
  structural_unavailable: "结构信息不可用",
  structural_limit: "结构查找超出限制",
  abi_unsupported: "不支持当前调用约定",
  field_type: "字段类型不匹配",
  instance_type: "实例类型不匹配",
  target_missing: "未找到目标",
  invalid_target: "目标无效",
  unavailable: "功能不可用",
  unsupported: "暂不支持",
  hook_conflict: "功能冲突",
  not_ready: "会话尚未就绪",
  restore_failed: "还原失败",
  request_timeout: "请求超时",
  stop_timeout: "停止超时",
  native_missing: "缺少原生库",
  validation: "参数校验失败",
  storage: "设置读写失败",
};
export function reason(code: string) {
  return (reasons[code] ?? "操作失败") + "（" + code + "）";
}
export function errorText(error: CommandError) {
  return [
    reason(error.code),
    error.message,
    error.status == null ? "" : "状态码 " + error.status,
    ...error.fields.map((f) => f.field + " · " + f.message),
  ]
    .filter(Boolean)
    .join(" · ");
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
  if ("enabled" in value)
    return (
      (value.enabled ? "开启 " : "关闭 · 保留 ") +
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
    security.add(item.id, item.title, item.description);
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
