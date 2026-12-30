import { expect, test } from "@playwright/test";
import {
  exercises,
  replay,
  emptyPractice,
  previewEvent,
  initial,
  valid,
  sanity,
  predictions,
  report,
  type Choice,
} from "../frontend/game-enhancement/practice";
import catalog from "../crates/game-enhancement/data/catalog.json" with { type: "json" };

const fixture = (settings: Record<string, Choice>, elapsedMs = 0) => ({
  ...emptyPractice(),
  settings,
  elapsedMs,
});
const choice = (value = 0, mode = 0) => ({ value, mode });
const sample = (id: string, value = 0, mode = 0) =>
  replay(fixture({ [id]: choice(value, mode) }));
type Result = ReturnType<typeof replay>;
const checks: Record<string, (s: Result) => unknown> = {
  M01: (s) => s.ops.skip,
  M03: (s) => [s.scores.expected, s.scores.parry],
  M04: (s) => s.damage.out,
  M05: (s) => s.damage.incoming,
  M06: (s) => s.damage.layer,
  M07: (s) => s.damage.incoming,
  M08: (s) => s.units.map((u) => u.hp),
  M09: (s) => s.units.map((u) => u.after),
  M10: (s) => s.units.map((u) => u.sp),
  M11: (s) => [s.scores.clash, s.scores.expected],
  M12: (s) => s.scores.coin,
  M13: (s) => s.opponents.first,
  M14: (s) => s.opponents.second,
  M15: (s) => s.opponents.onEntry,
  M16: (s) => s.supplies.after,
  M17: (s) => [s.supplies.left, s.supplies.after],
  M18: (s) => [s.ops.card, s.ops.submissions],
  M19: (s) => s.exploration.members,
  M20: (s) => s.exploration.members,
  M21: (s) => s.exploration.attack,
  M22: (s) => s.exploration.base,
  M23: (s) => s.exploration.counts,
  M24: (s) => s.exploration.distance,
  A07: (s) => s.opponents.first,
  A10: (s) => s.units[0].hp,
  A11: (s) => s.scores.heads,
  A12: (s) => s.units.map((u) => u.after),
  A14: (s) => [s.damage.out, s.damage.incoming],
  A17: (s) => [s.units[0].hp, s.units[0].sp],
  A18: (s) => s.units[0].shield,
  A19: (s) => s.units[0].speed,
  A20: (s) => s.units[0].staggered,
  A21: (s) => s.opponents.first,
  A24: (s) => s.effects.now,
  A25: (s) => s.effects.now,
  A27: (s) => s.supplies.counts,
  A28: (s) => s.supplies.display,
  A29: (s) => s.ops.remaining,
  A30: (s) => s.ops.target,
  A31: (s) => s.ops.source,
};
const expected: Record<string, unknown> = {
  M01: true,
  M03: [10, 9],
  M04: 36,
  M05: 4,
  M06: "生命结算",
  M07: 0,
  M08: [100, 80, 70],
  M09: [25, -18, 5],
  M10: [30, 30, 5],
  M11: [11, 11],
  M12: 6,
  M13: [0, 80],
  M14: [0, 0],
  M15: 0,
  M16: 2,
  M17: [5, 4],
  M18: [2, 1],
  M19: [
    [100, 100],
    [80, 80],
  ],
  M20: [
    [150, 150],
    [150, 150],
  ],
  M21: 30,
  M22: 50,
  M23: [1, 3, 1],
  M24: 8,
  A07: [0, 0],
  A10: 75,
  A11: true,
  A12: [45, 45, 5],
  A14: [96, 0],
  A17: [100, 45],
  A18: 100,
  A19: 6,
  A20: false,
  A21: [0, 80],
  A24: { 防御: 2, 束缚: 1, 强化: 3 },
  A25: { 束缚: 1 },
  A27: [1000, 12],
  A28: 999999,
  A29: 300,
  A30: "敌乙",
  A31: "手动",
};

for (const rule of exercises) {
  test(
    rule.id +
      " " +
      (rule.alias ?? "") +
      " " +
      rule.title +
      " · 默认关闭、应用和复位",
    () => {
      const id = rule.id;
      const base = id === "A30" ? fixture({ M18: choice() }) : emptyPractice();
      const value = initial(rule);
      expect(valid(rule, value)).toBe(true);
      expect(valid(rule, choice((rule.max ?? 0) + 1))).toBe(false);
      expect(valid(rule, choice((rule.min ?? 0) - 1))).toBe(false);
      expect(valid(rule, choice(value.value, rule.modes?.length ?? 1))).toBe(
        false,
      );
      expect(base.settings[id]).toBeUndefined();
      const enabled = previewEvent(base, { id, choice: value });
      const result = replay(enabled);
      expect(result.errors).toEqual([]);
      expect(checks[id](result)).toEqual(expected[id]);
      expect(report(rule.group, result)).not.toEqual(
        report(rule.group, replay(base)),
      );
      expect(replay(previewEvent(enabled, { id, choice: null }))).toEqual(
        replay(base),
      );
      expect(base.settings[id]).toBeUndefined();
    },
  );
}
test("目录核对、M25 和 X 类拒绝、故障隔离", () => {
  const ids = exercises.flatMap((e) => (e.alias ? [e.id, e.alias] : [e.id]));
  const covered = new Set([...ids, "M02", "A08", "M25", "B13"]);
  expect(covered.size).toBe(60);
  expect(
    catalog
      .filter((c) => c.category === "修改" && !covered.has(c.id))
      .map((c) => c.id),
  ).toEqual(["X01", "X02", "X03", "X05", "A13", "A35"]);
  for (const id of ["M25", "B13", "X01", "X02", "X03", "X05", "A13", "A35"]) {
    expect(() =>
      previewEvent(emptyPractice(), { id, choice: choice() }),
    ).toThrow();
  }
  const result = replay(
    fixture({ M04: choice(-1), M05: choice(50), M25: choice() }),
  );
  expect(result.errors).toEqual(["M04", "M25"]);
  expect(result.damage).toMatchObject({ out: 16, incoming: 4 });
});
test("M02 A08 时间推进、探索叠加和 A29 每轮至多一次", () => {
  const start = fixture({ A29: choice(300), M24: choice(200) });
  expect(replay(start).ops.submissions).toBe(0);
  const tick = previewEvent(start, undefined, 299);
  expect(replay(tick).ops.remaining).toBe(1);
  expect(replay(previewEvent(tick, undefined, 1)).ops.submissions).toBe(1);
  expect(replay(previewEvent(tick, undefined, 10000)).ops.submissions).toBe(1);
  expect(replay(tick, 5).exploration.distance).toBe(40);
  expect(replay(tick, 1).exploration.distance).toBe(8);
  expect(
    replay(
      fixture({ M18: choice(), A31: choice(), A30: choice(), A29: choice(0) }),
    ).ops,
  ).toMatchObject({
    card: 1,
    source: "手动",
    submissions: 1,
    target: undefined,
  });
  for (const scene of ["选择分支", "已离场"] as const)
    expect(replay(fixture({ M01: choice() }), 1, scene).ops.skip).toBe(false);
});
test("单次削血和持续效果、免伤、护甲计算层与负理智", () => {
  expect(sample("M13", 35, 1).opponents).toMatchObject({
    first: [110, 35],
    second: [100, 25],
  });
  expect(
    replay(fixture({ M13: choice(35), M14: choice() })).opponents,
  ).toMatchObject({ first: [35, 0], second: [0, 0] });
  expect(
    replay(fixture({ M07: choice(), M05: choice(900) })).damage.incoming,
  ).toBe(0);
  expect(replay(fixture({ M06: choice(), M04: choice(200) })).damage.out).toBe(
    32,
  );
  expect(sample("M10", -45, 2).units.map((u) => u.sp)).toEqual([25, -45, 5]);
  expect(sanity(22, 14, true)).toBe(22);
  expect(sanity(2, -4, true)).toBe(2);
  expect(sanity(-24, -10, true)).toBe(-10);
  expect(sanity(-44, -52, false)).toBe(-45);
  expect(sample("A17", 0, 2).units.map((u) => u.hp)).toEqual([100, 80, 120]);
});
test("硬币朝向与负威力、状态生效轮、资源为零和探索覆盖", () => {
  const settings = { M03: choice(15), M12: choice(-9), A11: choice() };
  expect(predictions(settings, false)).toMatchObject({
    coin: -5,
    clash: 3,
    expected: 3,
    hit: 5,
  });
  expect(sample("A24", 3, 2).effects.later).toEqual({ 强化: 3 });
  expect(sample("A25", 0, 2).effects.enemies).toEqual(0);
  expect(sample("A27", 0, 2).supplies.counts).toEqual([10004, 10012]);
  expect(
    replay(fixture({ M17: choice(0), M16: choice() })).supplies,
  ).toMatchObject({ left: 0, used: false, after: 0 });
  expect(
    replay(fixture({ M21: choice(30), M22: choice(75) })).exploration.attack,
  ).toBe(105);
});
