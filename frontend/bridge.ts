import { invoke } from "@tauri-apps/api/core";
export type Config = {
  progress_window: boolean;
  crash_logs: boolean;
  bundles: boolean;
  auto_check: boolean;
  update_feed: string;
  game: string;
  theme: string;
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
  presets: number[];
  sync_presets: boolean;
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
  pendingVersion?: string;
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
  root: string;
  installed: string[];
  packages: string[];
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
  | "check_update"
  | "apply_update"
  | "local_update"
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
  | "sync_presets"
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
  | "preload"
  | "network"
  | "extract"
  | "launch"
  | "diagnose";
export const request = <T>(
  action: Action,
  args: Record<string, unknown> = {},
) => invoke<T>("execute", { action, args });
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
  check_update: "检查更新",
  local_update: "导入更新",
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
  sync_presets: "同步文本资源",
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
  fetch: "获取汉化",
  preload: "预下载原文",
  network: "网络诊断",
  extract: "提取 TextAsset",
  launch: "启动游戏",
  diagnose: "环境诊断",
};
