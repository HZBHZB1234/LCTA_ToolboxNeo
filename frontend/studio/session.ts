import { shallowReactive, shallowRef, reactive, computed } from "vue";
import type { Project, Row, Traffic, Action, Stats } from "../bridge";

export type Patch = {
  changes: Array<Pick<Row, "cn" | "method" | "issues"> & { index: number }>;
  memory: number;
};
export type Scope = "kr" | "jp" | "en" | "memory" | "rules" | "model" | "terms";
export const scopes: Record<Scope, string> = {
  kr: "韩文",
  jp: "日文",
  en: "英文",
  memory: "翻译记忆",
  rules: "离线规则",
  model: "模型译文",
  terms: "术语匹配",
};
export function includesRow(r: Row, scope: Scope) {
  if (scope === "kr" || scope === "jp" || scope === "en") return !!r[scope];
  if (scope === "memory") return r.method === "记忆";
  if (scope === "rules") return r.method === "句型" || r.method === "统一译名";
  if (scope === "model") return ["模型", "审校", "同组复用"].includes(r.method);
  return (
    (!!r.hints && Object.keys(r.hints).length > 0) ||
    /\[[A-Za-z0-9_:.-]+\]/.test(original(r))
  );
}
export type NetworkJob = {
  action: Action;
  running: boolean;
  stage: string;
  percent: number;
  traffic?: Traffic;
  started: number;
  stats?: Stats;
  ended?: number;
  failed?: boolean;
  account?: string;
  model?: string;
  kind?: string;
};
const emptyTotals = () => ({
  kr: 0,
  jp: 0,
  en: 0,
  memory: 0,
  rules: 0,
  model: 0,
  terms: 0,
});
export type Filter = "all" | "pending" | "issue" | "dirty";
export const needs = (row: Row) => !row.cn?.trim() || !!row.issues.length;
export const original = (row: Row) => row.kr || row.en || row.jp || "";
const searchable = (r: Row) =>
  [r.label, r.speaker, r.kind, r.cn, r.en, r.jp, r.kr].join("\n").toLowerCase();

export function createSession() {
  const project = shallowRef<Project>();
  const activity = shallowRef<NetworkJob>();
  const totals = shallowRef(emptyTotals());
  const drafts = shallowReactive(new Map<number, string>());
  const state = reactive({
    view: "network" as "network" | "editor",
    offline: undefined as boolean | undefined,
    scope: "" as Scope | "",
    index: 0,
    filter: "all" as Filter,
    query: "",
    focus: false,
    pending: 0,
    issues: 0,
    revision: 0,
  });
  const rows = computed(() => project.value?.rows ?? []);
  let searchIndex: string[] = [];

  function reset() {
    project.value = undefined;
    activity.value = undefined;
    totals.value = emptyTotals();
    drafts.clear();
    searchIndex = [];
    Object.assign(state, {
      view: "network",
      index: 0,
      query: "",
      filter: "all",
      scope: "",
      focus: false,
      pending: 0,
      issues: 0,
    });
    state.revision++;
  }

  function open(p: Project, keepPosition = false) {
    if (!keepPosition || project.value?.file !== p.file) {
      state.index = 0;
      state.query = "";
      state.filter = "all";
      state.scope = "";
      state.view = "network";
      state.focus = false;
    }
    if (state.index >= p.rows.length) state.index = 0;
    drafts.clear();
    searchIndex = [];
    state.pending = 0;
    state.issues = 0;
    const counts = emptyTotals();
    const keys = Object.keys(counts) as Scope[];
    for (const row of p.rows) {
      for (const key of keys) if (includesRow(row, key)) counts[key]++;
      if (needs(row)) state.pending++;
      if (row.issues.length) state.issues++;
    }
    totals.value = counts;
    project.value = { ...p, rows: shallowReactive(p.rows) };
    state.revision++;
  }

  function set(index: number, text: string) {
    if (text === rows.value[index]?.cn) drafts.delete(index);
    else drafts.set(index, text);
  }
  function edits(only?: number) {
    const indices = only === undefined ? [...drafts.keys()] : [only];
    return {
      file: project.value?.file,
      edits: indices.map((index) => {
        const row = rows.value[index];
        return {
          index,
          path: row.path,
          label: row.label,
          before: row.cn,
          source: original(row),
          text: drafts.get(index) ?? row.cn,
        };
      }),
    };
  }
  function apply({ changes }: Patch) {
    const counts = { ...totals.value };
    for (const { index, ...fields } of changes) {
      const before = rows.value[index];
      const after = { ...before, ...fields };
      for (const key of ["memory", "rules", "model"] as const)
        counts[key] +=
          Number(includesRow(after, key)) - Number(includesRow(before, key));
      rows.value[index] = after;
      if (searchIndex[index]) searchIndex[index] = searchable(after);
      state.pending += Number(needs(after)) - Number(needs(before));
      state.issues +=
        Number(!!after.issues.length) - Number(!!before.issues.length);
      if (drafts.get(index) === after.cn) drafts.delete(index);
    }
    totals.value = counts;
    state.revision++;
  }
  // Build only on the first search. Subsequent saves touch one entry.
  function matches(index: number, query: string) {
    return (searchIndex[index] ??= searchable(rows.value[index])).includes(
      query,
    );
  }
  return {
    project,
    rows,
    drafts,
    state,
    activity,
    totals,
    reset,
    open,
    set,
    apply,
    edits,
    matches,
  };
}
export type Studio = ReturnType<typeof createSession>;
