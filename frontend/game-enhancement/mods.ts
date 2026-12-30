// Real modification controls: shared shapes with the native `mods` module.
import rules from "../../crates/game-enhancement/data/mods.json" with { type: "json" };

export type ModAction = {
  id: number;
  kind: string;
  target?: number;
  value?: number;
  turn?: number;
  mode?: number;
  name?: string;
};
export type Mods = {
  storySkip: boolean;
  timeScale: number;
  paralyzeFix: number | null;
  damageDealt: number | null;
  damageTaken: number | null;
  damageLayer: number;
  allyProtect: boolean;
  spProtect: boolean;
  sanityLock: boolean;
  clashBonus: number | null;
  coinBonus: number | null;
  killOnHit: boolean;
  spawnKill: boolean;
  danteKeep: boolean;
  autoBattle: boolean;
  unlockSkins: boolean;
  coinFix: number;
  rpgAttackAdd: number | null;
  rpgAttackSet: number | null;
  rpgSpeed: number | null;
  autoSubmit: number | null;
  autoTarget: boolean;
  action?: ModAction | null;
};
export type Field = {
  key: string;
  id: string;
  alias?: string;
  title: string;
  group: string;
  kind: "switch" | "time" | "optional" | "select";
  risk: string;
  min?: number;
  max?: number;
  step?: number;
  initial?: number;
  unit?: string;
  presets?: number[];
  options?: { value: number; label: string }[];
};
export type ActionDef = {
  kind: string;
  id: string;
  alias?: string;
  title: string;
  group: string;
  risk: string;
  target: "none" | "ally" | "any" | "enemy" | "item";
  value?: { min: number; max: number; initial: number };
  turn?: boolean;
  name?: boolean;
};
export const fields: Field[] = (rules as { fields: Field[] }).fields;
export const actions: ActionDef[] = (rules as { actions: ActionDef[] }).actions;
export const fieldGroups = [...new Set(fields.map((f) => f.group))];
export const actionGroups = [...new Set(actions.map((a) => a.group))];

export function defaultMods(): Mods {
  return {
    storySkip: false,
    timeScale: 0,
    paralyzeFix: null,
    damageDealt: null,
    damageTaken: null,
    damageLayer: 0,
    allyProtect: false,
    spProtect: false,
    sanityLock: false,
    clashBonus: null,
    coinBonus: null,
    killOnHit: false,
    spawnKill: false,
    danteKeep: false,
    autoBattle: false,
    unlockSkins: false,
    coinFix: 0,
    rpgAttackAdd: null,
    rpgAttackSet: null,
    rpgSpeed: null,
    autoSubmit: null,
    autoTarget: false,
    action: null,
  };
}
/** Fills missing fields from older snapshots; keeps unknown values out. */
export function normalizeMods(raw: Partial<Mods> | undefined | null): Mods {
  const out = defaultMods();
  if (!raw) return out;
  for (const key of Object.keys(out) as (keyof Mods)[]) {
    if (key === "action") {
      out.action = raw.action ?? null;
      continue;
    }
    if (raw[key] !== undefined) (out as Record<string, unknown>)[key] = raw[key];
  }
  return out;
}
export function isActive(m: Mods): boolean {
  return (
    m.storySkip ||
    (m.timeScale !== 0 && m.timeScale !== 100) ||
    m.paralyzeFix !== null ||
    m.damageDealt !== null ||
    m.damageTaken !== null ||
    m.damageLayer !== 0 ||
    m.allyProtect ||
    m.spProtect ||
    m.sanityLock ||
    m.clashBonus !== null ||
    m.coinBonus !== null ||
    m.killOnHit ||
    m.spawnKill ||
    m.danteKeep ||
    m.autoBattle ||
    m.unlockSkins ||
    m.coinFix !== 0 ||
    m.rpgAttackAdd !== null ||
    m.rpgAttackSet !== null ||
    m.rpgSpeed !== null ||
    m.autoSubmit !== null ||
    m.autoTarget
  );
}
export function validMods(m: Mods): boolean {
  const int = (v: unknown, min: number, max: number) =>
    typeof v === "number" && Number.isInteger(v) && v >= min && v <= max;
  return (
    (m.timeScale === 0 || (m.timeScale >= 50 && m.timeScale <= 1000)) &&
    (m.paralyzeFix === null || int(m.paralyzeFix, -20, 20)) &&
    (m.damageDealt === null || int(m.damageDealt, 1, 100000)) &&
    (m.damageTaken === null || int(m.damageTaken, 0, 100000)) &&
    int(m.damageLayer, 0, 2) &&
    (m.clashBonus === null || int(m.clashBonus, -1000, 1000)) &&
    (m.coinBonus === null || int(m.coinBonus, -1000, 1000)) &&
    int(m.coinFix, 0, 2) &&
    (m.rpgAttackAdd === null || int(m.rpgAttackAdd, 0, 999999)) &&
    (m.rpgAttackSet === null || int(m.rpgAttackSet, 1, 99999999)) &&
    (m.rpgSpeed === null || int(m.rpgSpeed, 10, 2000)) &&
    (m.autoSubmit === null || int(m.autoSubmit, 0, 5000))
  );
}
export function sameMods(a: Mods, b: Mods): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
/** Human readable diff summary for the confirmation dialog. */
export function changes(next: Mods, prev: Mods): string[] {
  const out: string[] = [];
  for (const key of Object.keys(next) as (keyof Mods)[]) {
    if (key === "action") continue;
    if (JSON.stringify(next[key]) !== JSON.stringify(prev[key])) {
      const def = fields.find((f) => f.key === key);
      out.push(`${def?.title ?? key}：${displayValue(def, next)}`);
    }
  }
  return out;
}
export function displayValue(def: Field | undefined, m: Mods): string {
  if (!def) return "—";
  const value = (m as Record<string, unknown>)[def.key];
  if (def.kind === "switch" || def.kind === "select") {
    if (def.kind === "select")
      return (
        def.options?.find((o) => o.value === value)?.label ?? String(value)
      );
    return value ? "开启" : "关闭";
  }
  if (def.kind === "time")
    return !value
      ? "关闭"
      : `${((value as number) / 100).toFixed(2).replace(/\.?0+$/, "")}×`;
  if (value === null || value === undefined) return "关闭";
  return def.unit === "%"
    ? `${value}%`
    : def.unit
      ? `${value} ${def.unit}`
      : String(value);
}
export type ActionForm = {
  kind: string;
  target: number;
  targetId: string;
  value: number;
  turn: number;
  name: string;
};
export function initialActionForm(def: ActionDef): ActionForm {
  return {
    kind: def.kind,
    target: def.target === "ally" ? 0 : def.target === "any" ? -1 : def.target === "enemy" ? 0 : 0,
    targetId: "",
    value: def.value?.initial ?? 0,
    turn: 1,
    name: "",
  };
}
export function actionTarget(def: ActionDef, form: ActionForm): number {
  if (def.target === "none") return 0;
  if (def.target === "item") {
    const id = Number(form.targetId);
    return Number.isInteger(id) ? id : 0;
  }
  if (form.targetId.trim() !== "") {
    const id = Number(form.targetId);
    return Number.isInteger(id) && id > 0 ? id : 0;
  }
  return form.target;
}
/** Returns an action payload or an error string. */
export function buildAction(
  def: ActionDef,
  form: ActionForm,
  id: number,
): ModAction | string {
  const target = actionTarget(def, form);
  if (def.target !== "none" && def.target !== "item") {
    if (form.targetId.trim() !== "" && (!Number.isInteger(target) || target <= 0))
      return "单位 ID 必须是正整数";
    if (def.target === "ally" && target < -1) return "目标不合法";
    if (target < -2 || target > 999999999) return "目标不合法";
  }
  if (def.target === "item" && target < 1) return "物品 ID 必须是正整数";
  if (def.value) {
    if (
      !Number.isInteger(form.value) ||
      form.value < def.value.min ||
      form.value > def.value.max
    )
      return `数值需在 ${def.value.min}–${def.value.max} 之间`;
  }
  if (def.name) {
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(form.name) || form.name.length > 48)
      return "状态名需为不超过 48 的 ASCII 枚举名";
  }
  if (def.turn && (!Number.isInteger(form.turn) || form.turn < 0 || form.turn > 999))
    return "持续回合需在 0–999 之间";
  const action: ModAction = {
    id,
    kind: def.kind,
    target,
    value: def.value ? form.value : 0,
    mode: 0,
    name: def.name ? form.name : "",
  };
  if (def.turn) action.turn = form.turn;
  return action;
}
export function actionSummary(def: ActionDef, form: ActionForm): string {
  const target = actionTarget(def, form);
  const targetText =
    def.target === "none" || def.target === "item"
      ? def.target === "item"
        ? `物品 #${target}`
        : ""
      : target === 0
        ? "选中单位"
        : target === -1
          ? "我方全体"
          : target === -2
            ? "敌方全体"
            : `实例 #${target}`;
  const valueText = def.value ? ` · ${form.value}` : "";
  const nameText = def.name ? ` · ${form.name || "?"}` : "";
  return `${targetText}${valueText}${nameText}`.replace(/^ · /, "");
}
export function modTitle(id: string): string {
  return (
    fields.find((f) => f.id === id || f.alias === id)?.title ??
    actions.find((a) => a.id === id || a.alias === id)?.title ??
    id
  );
}
