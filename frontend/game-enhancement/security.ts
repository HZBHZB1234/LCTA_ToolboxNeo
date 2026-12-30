// Security options: shared shapes with the native `security` module.
import rules from "../../crates/game-enhancement/data/security.json" with { type: "json" };

export type InputStats = {
  mode: number;
  mouseReal: number;
  mouseSynth: number;
  keyReal: number;
  keySynth: number;
  jitter: number;
};
export type Outbound = {
  input: boolean;
  battleReport: boolean;
  settlement: boolean;
  stage: boolean;
  rpg: boolean;
  other: boolean;
};
export type Security = {
  input: InputStats;
  outbound: Outbound;
  panelCheck: boolean;
};
export type SecurityStatus = {
  inputMode?: number;
  inputReady?: boolean;
  mouseReal?: number;
  mouseSynth?: number;
  keyReal?: number;
  keySynth?: number;
  jitter?: number;
  outboundInput?: boolean;
  outboundBattle?: boolean;
  outboundSettlement?: boolean;
  outboundStage?: boolean;
  outboundRpg?: boolean;
  outboundOther?: boolean;
};
export type DomainDef = { key: string; id: string; title: string; detail: string };
export type CoverageRow = {
  id: string;
  title: string;
  item: string;
  status: "covered" | "partial" | "none" | "na";
  note: string;
};
export const domains: DomainDef[] = (rules as { domains: DomainDef[] }).domains;
export const coverage: CoverageRow[] = (rules as { coverage: CoverageRow[] }).coverage;
export const MAX_COUNT = 1_000_000_000;
export const MAX_JITTER = 50;

export function defaultInput(): InputStats {
  return { mode: 0, mouseReal: 0, mouseSynth: 0, keyReal: 0, keySynth: 0, jitter: 0 };
}
export function defaultSecurity(): Security {
  return {
    input: defaultInput(),
    outbound: {
      input: false,
      battleReport: false,
      settlement: false,
      stage: false,
      rpg: false,
      other: false,
    },
    panelCheck: false,
  };
}
/** Fills missing fields from older snapshots and rejects out-of-range values. */
export function normalizeSecurity(raw: Partial<Security> | undefined | null): Security {
  const out = defaultSecurity();
  if (!raw) return out;
  const input = (raw.input ?? {}) as Partial<InputStats>;
  const mode = Number(input.mode ?? 0);
  out.input.mode = mode === 1 || mode === 2 ? mode : 0;
  for (const key of ["mouseReal", "mouseSynth", "keyReal", "keySynth"] as const) {
    const value = Number(input[key] ?? 0);
    out.input[key] = Number.isSafeInteger(value) && value >= 0 && value <= MAX_COUNT ? value : 0;
  }
  const jitter = Number(input.jitter ?? 0);
  out.input.jitter = Number.isInteger(jitter) && jitter >= 0 && jitter <= MAX_JITTER ? jitter : 0;
  const ob = (raw.outbound ?? {}) as Partial<Outbound>;
  out.outbound = {
    input: !!ob.input,
    battleReport: !!ob.battleReport,
    settlement: !!ob.settlement,
    stage: !!ob.stage,
    rpg: !!ob.rpg,
    other: !!ob.other,
  };
  out.panelCheck = !!raw.panelCheck;
  return out;
}
export function securityActive(s: Security): boolean {
  return (
    s.input.mode !== 0 ||
    s.outbound.input ||
    s.outbound.battleReport ||
    s.outbound.settlement ||
    s.outbound.stage ||
    s.outbound.rpg ||
    s.outbound.other ||
    s.panelCheck
  );
}
export function validSecurity(s: Security): boolean {
  return (
    [0, 1, 2].includes(s.input.mode) &&
    s.input.jitter >= 0 &&
    s.input.jitter <= MAX_JITTER &&
    [s.input.mouseReal, s.input.mouseSynth, s.input.keyReal, s.input.keySynth].every(
      (v) => Number.isSafeInteger(v) && v >= 0 && v <= MAX_COUNT,
    )
  );
}
export function sameSecurity(a: Security, b: Security): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
export function inputModeName(mode: number): string {
  return mode === 1 ? "自动" : mode === 2 ? "手动" : "关闭";
}
export function securityChanges(a: Security, b: Security): string[] {
  const out: string[] = [];
  if (a.input.mode !== b.input.mode)
    out.push(`输入统计模式：${inputModeName(a.input.mode)} → ${inputModeName(b.input.mode)}`);
  if (b.input.mode === 2) {
    for (const [key, label] of [
      ["mouseReal", "鼠标真实"],
      ["mouseSynth", "鼠标合成"],
      ["keyReal", "键盘真实"],
      ["keySynth", "键盘合成"],
    ] as const) {
      if (a.input[key] !== b.input[key])
        out.push(`${label}计数：${a.input[key]} → ${b.input[key]}`);
    }
    if (a.input.jitter !== b.input.jitter)
      out.push(`抖动上限：${a.input.jitter}% → ${b.input.jitter}%`);
  }
  for (const [key, label] of [
    ["input", "输入统计"],
    ["battleReport", "战报"],
    ["settlement", "结算"],
    ["stage", "关卡结算"],
    ["rpg", "RPG 存档"],
    ["other", "其它"],
  ] as const) {
    if (a.outbound[key] !== b.outbound[key])
      out.push(`出网净化·${label}：${a.outbound[key] ? "开" : "关"} → ${b.outbound[key] ? "开" : "关"}`);
  }
  if (a.panelCheck !== b.panelCheck)
    out.push(`实机自检（异常自动停用）：${a.panelCheck ? "开" : "关"} → ${b.panelCheck ? "开" : "关"}`);
  return out;
}
export function statusLabel(row: CoverageRow): string {
  return { covered: "已覆盖", partial: "部分", none: "未覆盖", na: "无适用字段" }[row.status];
}

// S10: surface the report-impact domains for currently enabled modifications.
export function impactFor(modIds: string[]): CoverageRow[] {
  const wanted = new Set(modIds);
  return coverage.filter((row) => wanted.has(row.id));
}
