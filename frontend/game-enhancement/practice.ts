// Deterministic, synthetic examples. No game data or real-session bridge.
import catalog from "../../crates/game-enhancement/data/catalog.json" with { type: "json" };
import rules from "../../crates/game-enhancement/data/practice.json" with { type: "json" };

export type Choice = { value: number; mode: number };
export type Trial = { id: string; choice: Choice | null };
export type Practice = {
  settings: Record<string, Choice>;
  elapsedMs: number;
  startedMs: number;
};
export type Rule = {
  id: string;
  group: string;
  title: string;
  risk: string;
  alias?: string;
  modes?: string[];
  min?: number;
  max?: number;
  initial?: number;
  label?: string;
};
export const exercises: Rule[] = rules.map((rule) => ({
  ...rule,
  title: catalog.find((row) => row.id === rule.id)!.title,
}));
export const initial = (rule: Rule): Choice => ({
  value: rule.initial ?? 0,
  mode: 0,
});
export function valid(rule: Rule, { value, mode }: Choice) {
  return (
    Number.isInteger(value) &&
    value >= (rule.min ?? 0) &&
    value <= (rule.max ?? 0) &&
    Number.isInteger(mode) &&
    mode >= 0 &&
    mode < (rule.modes?.length ?? 1)
  );
}
export const emptyPractice = (): Practice => ({
  settings: {},
  elapsedMs: 0,
  startedMs: 0,
});

// Used by the Vite preview and browser tests only. Desktop state comes from the
// offline supervisor after the fixture has acknowledged its configuration.
export function previewEvent(
  last: Practice | undefined,
  trial?: Trial,
  tick = 0,
): Practice {
  const result = last
    ? { ...last, settings: { ...last.settings } }
    : emptyPractice();
  if (trial) {
    const rule = exercises.find((r) => r.id === trial.id);
    if (!rule || (trial.choice && !valid(rule, trial.choice)))
      throw new Error("无效演练参数");
    if (trial.choice) result.settings[trial.id] = { ...trial.choice };
    else delete result.settings[trial.id];
    result.startedMs = result.elapsedMs;
  }
  result.elapsedMs += tick;
  return result;
}

// Every scenario starts from a fresh fixture. An edit replays the sample once.
// Heartbeats only advance the sample clock, never accumulate a one-shot change.
type Settings = Record<string, Choice | undefined>;
type Scene = "普通剧情" | "选择分支" | "已离场";
export function operations(
  s: Settings,
  time: number,
  scene: Scene,
  round: number,
) {
  const cards = [42, 83, 57];
  const targets = [
    { name: "敌甲", alive: false },
    { name: "敌乙", alive: true },
  ];
  const skip = !!s.M01 && scene === "普通剧情";
  const wait = s.A29?.value;
  const ready = wait !== undefined && time >= wait;
  const manual = !!s.A31;
  const automatic = !manual && (!!s.M18 || ready);
  const card = !manual && s.M18 ? cards.indexOf(Math.max(...cards)) + 1 : 1;
  const target =
    automatic && s.A30 ? targets.find((t) => t.alive)?.name : undefined;
  return {
    skip,
    card,
    target,
    round,
    source: manual ? "手动" : automatic ? (s.M18 ? "胜率" : "延迟") : "未提交",
    submissions: Number(manual || automatic),
    remaining:
      !manual && !s.M18 && wait !== undefined ? Math.max(0, wait - time) : 0,
  };
}

export function damage(s: Settings) {
  const preset = s.A14 && [5, 50, 999, 1][s.A14.mode];
  const output = (s.M04?.value ?? (preset ?? 1) * 100) / 100;
  const taken = (s.M05?.value ?? (preset && preset > 1 ? 0 : 100)) / 100;
  const protectedHp = !!s.M07 || (preset !== undefined && preset > 1);
  const late = s.M06?.mode === 0;
  const loss = (raw: number, armor: number, rate: number) =>
    Math.max(0, Math.round(late ? (raw - armor) * rate : raw * rate - armor));
  return {
    out: loss(20, 4, output),
    incoming: protectedHp ? 0 : loss(12, 2, taken),
    layer: late ? "生命结算" : "护甲前",
    protectedHp,
  };
}
export function predictions(s: Settings, paralyzed: boolean) {
  const coin = 4 + (s.M12?.value ?? 0);
  const heads = s.A11 ? s.A11.mode === 0 : false;
  const clash = 8 + (heads ? coin : 0) + (s.M11?.value ?? 0);
  const adjustment = paralyzed ? (s.M03?.value ?? 0) : 0;
  return {
    coin,
    heads,
    clash,
    expected: clash + adjustment,
    parry: clash - 1 + adjustment,
    hit: 10 + (heads ? coin : 0),
  };
}
export function sanity(current: number, next: number, protect: boolean) {
  return Math.max(-45, Math.min(45, protect ? Math.max(current, next) : next));
}
function roster(s: Settings) {
  const units = [
    { name: "甲", hp: 40, max: 100, sp: 25, speed: 3, staggered: true },
    { name: "乙", hp: 60, max: 80, sp: -18, speed: 5, staggered: false },
    { name: "敌甲", hp: 70, max: 120, sp: 5, speed: 2, staggered: false },
  ];
  return units.map((u, i) => {
    const ally = i < 2;
    const full = s.A17 && (s.A17.mode === i || s.A17.mode === 2);
    const setSp = s.M10 && (s.M10.mode === 0 || s.M10.mode === i + 1);
    const hp =
      full || (s.M08 && ally)
        ? u.max
        : s.A10?.mode === i
          ? Math.round((u.max * s.A10.value) / 100)
          : u.hp;
    const sp =
      full || (s.A12 && ally) ? 45 : ally && setSp ? s.M10!.value : u.sp;
    return {
      ...u,
      hp,
      sp,
      after: ally && !s.A12 ? sanity(sp, sp - 8, !!s.M09) : sp,
      shield: s.A18?.mode === i ? 100 : 0,
      speed: u.speed + (s.A19?.mode === i ? 3 : 0),
      staggered: u.staggered && s.A20?.mode !== i,
    };
  });
}
function effects(s: Settings) {
  const now: Record<string, number> = { 防御: 2, 束缚: 1 };
  const later: Record<string, number> = {};
  if (s.A24) {
    const key = s.A24.mode === 1 ? "防御" : "强化";
    const target = s.A24.mode === 2 ? later : now;
    target[key] = (target[key] ?? 0) + s.A24.value;
  }
  if (s.A25?.mode === 0) delete now.防御;
  return {
    now: s.A25?.mode === 1 ? {} : now,
    later,
    enemies: s.A25?.mode === 2 ? 0 : 2,
  };
}
function opponents(s: Settings) {
  const hp = [120, 90];
  const onEntry = s.M15 ? 0 : 80;
  if (s.A07) hp.fill(0);
  if (s.A21) hp[s.A21.mode] = 0;
  let pending = s.M13;
  const hit = (i: number) => {
    if (hp[i] === 0) return 0;
    if (pending?.mode === i) {
      hp[i] = Math.min(pending.value, hp[i]);
      pending = undefined;
    } else hp[i] = s.M14 ? 0 : Math.max(0, hp[i] - 10);
    return hp[i];
  };
  const first = [hit(0), hit(1)],
    second = [hit(0), hit(1)];
  return { first, second, onEntry };
}
function supplies(s: Settings) {
  const left = s.M17?.value ?? 2;
  const counts = [4, 12];
  if (s.A27) {
    const { mode, value } = s.A27;
    if (mode < 2) counts[mode] = value;
    else if (mode === 2) counts.forEach((_, i) => (counts[i] += 10000));
    else counts[0] = [1004, 9999, 0][mode - 3];
  }
  return {
    left,
    used: left > 0,
    after: Math.max(0, left - Number(!s.M16)),
    counts,
    display: s.A28 ? 999999 : 120,
  };
}
function exploration(s: Settings, pace: number) {
  const members = [
    [35, 100],
    [60, 80],
  ].map(([hp, max]) =>
    s.M20 ? [s.M20.value, s.M20.value] : [s.M19 ? max : hp, max],
  );
  const base = s.M22?.value ?? 20;
  const bag = [
    { kind: "饰品", n: 0, max: 1 },
    { kind: "饰品", n: 1, max: 3 },
    { kind: "补给", n: 1, max: 10 },
  ];
  const counts = bag.map((item) =>
    s.M23 && item.kind === "饰品" ? item.max : item.n,
  );
  return {
    members,
    base,
    attack: base + (s.M21?.value ?? 0),
    counts,
    distance: (4 * pace * (s.M24?.value ?? 100)) / 100,
  };
}
export function replay(
  run: Practice,
  pace = 1,
  scene: Scene = "普通剧情",
  round = 1,
) {
  const s: Settings = {};
  const errors: string[] = [];
  for (const [id, choice] of Object.entries(run.settings)) {
    const rule = exercises.find((r) => r.id === id);
    if (!rule || !choice || !valid(rule, choice)) errors.push(id);
    else s[id] = choice;
  }
  return {
    errors,
    ops: operations(
      s,
      Math.max(0, run.elapsedMs - run.startedMs),
      scene,
      round,
    ),
    damage: damage(s),
    scores: predictions(s, true),
    units: roster(s),
    effects: effects(s),
    opponents: opponents(s),
    supplies: supplies(s),
    exploration: exploration(s, pace),
  };
}

export function report(
  group: string,
  r: ReturnType<typeof replay>,
): [string, string][] {
  const {
    ops,
    damage: d,
    scores: c,
    units,
    effects: e,
    opponents: f,
    supplies: t,
    exploration: x,
  } = r;
  const buffs = (v: Record<string, number>) =>
    Object.entries(v)
      .map(([k, n]) => k + " × " + n)
      .join("、") || "无";
  switch (group) {
    case "流程":
      return [
        ["剧情", ops.skip ? "跳过一次" : "保留"],
        ["选择", "卡 " + ops.card + " · " + (ops.target ?? "原目标")],
        [
          "本轮提交",
          ops.remaining
            ? "还需 " + ops.remaining + " ms"
            : ops.source + " · " + ops.submissions + " 次",
        ],
      ];
    case "伤害":
      return [
        ["结算位置", d.layer],
        ["输出（20，护甲 4）", String(d.out)],
        ["承伤（12，护甲 2）", d.incoming + (d.protectedHp ? " · 保护" : "")],
      ];
    case "判定":
      return [
        ["硬币", (c.heads ? "正面" : "反面") + " · 威力 " + c.coin],
        ["麻痹预测 / 拼点预测", c.expected + " / " + c.parry],
        ["实际拼点 / 命中伤害", c.clash + " / " + c.hit],
      ];
    case "单位":
      return units.flatMap((u): [string, string][] => [
        [u.name + " · HP / 护盾", u.hp + " / " + u.max + " · 盾 " + u.shield],
        [
          "SP → 消耗后 · 速度",
          u.sp +
            " → " +
            u.after +
            " · " +
            u.speed +
            (u.staggered ? " · 混乱" : ""),
        ],
      ]);
    case "状态":
      return [
        ["甲 · 当前", buffs(e.now)],
        ["甲 · 下轮", buffs(e.later)],
        ["敌方词条数", String(e.enemies)],
      ];
    case "敌方":
      return [
        ["第一次受击（甲 / 乙）", f.first.join(" / ")],
        ["第二次受击（甲 / 乙）", f.second.join(" / ")],
        ["下一波登场生命", String(f.onEntry)],
      ];
    case "资源":
      return [
        [
          "树苗 · 使用前后",
          t.left + " → " + t.after + (t.used ? "" : " · 不可用"),
        ],
        ["道具甲 / 乙", t.counts.join(" / ")],
        ["样例狂气", String(t.display)],
      ];
    case "探索":
      return [
        ["队员生命", x.members.map((v) => v.join("/")).join(" · ")],
        ["基础 / 最终攻击", x.base + " / " + x.attack],
        ["饰品甲 / 乙 / 补给", x.counts.join(" / ")],
        ["每秒移动距离", x.distance.toFixed(2)],
      ];
    default:
      return [];
  }
}
