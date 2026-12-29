import { invoke } from "@tauri-apps/api/core";
export interface LocalStyle {
  details: boolean;
  gifts: boolean;
  buffs: boolean;
  ego: boolean;
  skills: boolean;
  skill_rate: number;
  bubble: "original" | "plain" | "color" | "gradient";
  bubble_rate: number;
  voices: boolean;
  events: boolean;
  tips: boolean;
  replacements: boolean;
}
export const defaultStyle = (): LocalStyle => ({
  details: false,
  gifts: false,
  buffs: false,
  ego: false,
  skills: false,
  skill_rate: 4,
  bubble: "original",
  bubble_rate: 4,
  voices: false,
  events: false,
  tips: false,
  replacements: false,
});
export type Language = {
  id: string;
  label: string;
  channel?: string;
  enhanced?: boolean;
  managed?: boolean;
  report?: {
    changed: number;
    source: string;
    warning: string;
    voices: number;
    options: number;
    skipped: number;
    missingSkills: number;
  };
};
export const current = (s: Status) =>
  s.languages?.find((x) => x.id === s.active)?.label ||
  s.active ||
  "尚未启用汉化";
export type Config = {
  progress_window: boolean;
  crash_logs: boolean;
  bundles: boolean;
  game: string;
  theme: string;
  translation_canvas: boolean;
  command_palette: boolean;
  endpoint: string;
  model: string;
  mode: string;
  lang: string;
  timeout: number;
  input_rate: number;
  output_rate: number;
  auto_update: boolean;
  source: string;
  configured: boolean;
  style: LocalStyle;
  optimize_cdn: boolean;
  concurrency: number;
  rpm: number;
  tpm: number;
  preload: boolean;
  spacing: boolean;
  highlight: boolean;
  short: boolean;
  notice: boolean;
};
export type Row = {
  label: string;
  group: string;
  kind: string;
  path: string;
  kr: string;
  jp: string;
  en: string;
  cn: string;
  issues: string[];
  method: string;
  speaker: string;
  hints?: Record<string, string>;
};
export type LiveLane = {
  id: string;
  name: string;
  model: string;
  kind: string;
  active: number;
  peak: number;
  limit: number;
  requests: number;
  replies: number;
  rows: number;
  errors: number;
  tokens: number;
  ms: number;
  disabled: boolean;
  waiting: boolean;
};
export type Delivery = {
  seq: number;
  id: string;
  phase: string;
  count: number;
  ms: number;
  text: string;
};
export type RouteSettings = { id: string; model: string; concurrency: number };
export type RouteChange = {
  id: string;
  backups: string[];
  enabled: boolean;
  parallel?: boolean;
  settings?: RouteSettings[];
};
export type Traffic = {
  network?: { parallel: boolean; lanes: LiveLane[]; tape: Delivery[] } | null;
  requests: number;
  replies: number;
  reviews: number;
  terms: number;
  tokens: number;
  memory: number;
  rules: number;
  switches: number;
  last?: {
    from: string;
    to: string;
    provider: string;
    model: string;
    reason: string;
  } | null;
};
export type Project = {
  traffic?: Traffic;
  batchResult?: { generated: boolean; finished: number; issues: number };
  glossary?: Record<string, string>;
  file: string;
  rows: Row[];
  terms: number;
  sample: boolean;
};
export type Price = { currency: string; input: number; output: number };
export type Model = {
  id: string;
  name: string;
  other: boolean;
  price?: Price | null;
  json?: boolean | null;
  reasoning?: boolean | null;
  context?: number | null;
};
export type Preset = {
  id: string;
  name: string;
  search: string;
  category: string;
  protocol: string;
  endpoint: string;
  currency: string;
  note: string;
  regions: Record<string, string>;
};
export type Profile = {
  id: string;
  kind: string;
  name: string;
  endpoint: string;
  workspace: string;
  protocol: string;
  model: string;
  concurrency: number;
  timeout: number;
  rpm: number;
  tpm: number;
  reasoning: string;
  prices: Record<string, Price>;
  favorites: string[];
  recent: string[];
  models: Model[];
  updated: number;
  hasKey?: boolean;
};
export type Totals = {
  provider: string;
  model: string;
  currency: string;
  calls: number;
  input: number | null;
  output: number | null;
  cost: number | null;
  reported: number;
  priced: number;
  cached: number | null;
  reasoning: number | null;
  allowance: number | null;
};
export type Status = {
  services?: {
    fallback?: boolean;
    parallel?: boolean;
    backups?: string[];
    accounts: Profile[];
    active: string;
    catalog: Preset[];
  };
  byAccount?: Totals[];
  version: string;
  usage?: Totals;
  bundles?: {
    time: number;
    total: number;
    missing: number;
    bytes: number;
    unmapped: string[];
    source: string;
    failed?: { file: string; error: string }[];
    written?: number;
    cancelled?: boolean;
  };
  previous?: boolean;
  gaps?: {
    active: string;
    files: { name: string; count: number }[];
    count: number;
    changed: number;
    skipped: number;
  };
  config: Config;
  stylePending?: boolean;
  root: string;
  installed: string[];
  languages?: Language[];
  generated?: string;
  steamState?: {
    state: "available" | "unknown" | "conflict" | "moved" | "ready";
    account?: string;
    existing?: boolean;
    backup?: boolean;
  };
  font?: { name: string };
  fonts: string[];
  canUndo: boolean;
  resumable: boolean;
  moved: boolean;
  location?: string;
  coverage?: {
    mobile: number;
    reference: number;
    original: number;
    ambiguous: number;
  };
  active: string;
  memory: number;
  valid: boolean;
  history: { at: number; name: string; message: string; ok: boolean }[];
  project: boolean;
  steam: string;
  cache: string | null;
  network: { host: string; ms: number; status: number }[];
  canApply: boolean;
};
export type Action =
  | "provider"
  | "bundle_scan"
  | "bundles"
  | "apply_update"
  | "skip_update"
  | "crash_export"
  | "repack"
  | "clear_cache"
  | "previous"
  | "batch"
  | "scan"
  | "steam"
  | "steam_restore"
  | "notice_sync"
  | "notice_restore"
  | "ready"
  | "snapshot"
  | "project"
  | "save"
  | "choose"
  | "folder"
  | "demo"
  | "open"
  | "rules"
  | "translate"
  | "review"
  | "export"
  | "import"
  | "font"
  | "enhance"
  | "generate"
  | "mobile"
  | "migrate"
  | "return_cache"
  | "drop"
  | "setup"
  | "undo_setup"
  | "install"
  | "change"
  | "remove"
  | "restore"
  | "fetch"
  | "prepare_now"
  | "preload"
  | "network"
  | "extract"
  | "launch"
  | "diagnose";
// The desktop backend has one foreground job slot. A preference write must
// finish before the next command (including one from the provider editor).
let foreground = Promise.resolve();
export function request<T>(action: Action, args: Record<string, unknown> = {}) {
  const execute = () => invoke<T>("execute", { action, args });
  if (action === "ready") return execute();
  const result = foreground.then(execute);
  foreground = result.then(
    () => {},
    () => {},
  );
  return result;
}
export type Stats = {
  completed: number;
  total: number;
  speed: number;
  eta: number | null;
  active: number;
  limit: number;
};
export const dropped = () =>
  invoke<{ token: string; path: string; kind: string } | null>("dropped");
export const task = (cancel = false) =>
  invoke<{
    stats?: Stats;
    traffic?: Traffic;
    stage: string;
    percent: number;
    cancel: boolean;
  } | null>("task", {
    cancel,
  });
export const titles: Record<Action, string> = {
  provider: "模型服务",
  bundles: "下载游戏资源",
  bundle_scan: "扫描资源",
  skip_update: "忽略此版本",
  apply_update: "重启并安装",
  crash_export: "打包游戏日志",
  repack: "重打包 Unity 资源",
  clear_cache: "清理缓存",
  previous: "恢复草稿",
  scan: "扫描缺失",
  batch: "增量补译",
  steam: "接管启动项",
  steam_restore: "还原启动项",
  notice_sync: "同步公告",
  notice_restore: "还原公告",
  ready: "界面已就绪",
  snapshot: "载入",
  project: "打开项目",
  save: "保存设置",
  choose: "选择目录",
  folder: "打开目录",
  demo: "预览示例",
  open: "读取原文",
  rules: "离线处理",
  translate: "模型翻译",
  review: "保存修订",
  export: "导出译文",
  import: "导入汉化",
  font: "应用字体",
  enhance: "应用文本增强",
  generate: "生成完整汉化包",
  mobile: "转换手机端汉化",
  migrate: "迁移游戏缓存",
  return_cache: "还原游戏缓存",
  drop: "处理拖入文件",
  setup: "推荐配置",
  undo_setup: "撤销推荐配置",
  install: "部署语言包",
  change: "切换语言包",
  remove: "卸载语言包",
  restore: "恢复配置",
  fetch: "下载并启用",
  prepare_now: "增量预下载",
  preload: "预下载原文",
  network: "网络诊断",
  extract: "提取 TextAsset",
  launch: "启动游戏",
  diagnose: "环境诊断",
};
export type FontFaceInfo = {
  id: string;
  full?: string;
  postscript?: string;
  chinese: boolean;
};
export const fontFaces = (ids: string[]) =>
  invoke<FontFaceInfo[]>("font_faces", { ids });
