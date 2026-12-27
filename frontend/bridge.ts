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
  mods: boolean;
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
};
export type Project = {
  glossary?: Record<string, string>;
  file: string;
  rows: Row[];
  terms: number;
  sample: boolean;
};
export type Status = {
  version: string;
  pendingVersion?: string;
  usage?: {
    calls: number;
    input: number | null;
    output: number | null;
    cost: number | null;
    priced: number;
    reported: number;
  };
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
    skipped: number;
  };
  config: Config;
  root: string;
  installed: string[];
  packages: string[];
  mods: string[];
  enabled: string[];
  active: string;
  memory: number;
  hasKey: boolean;
  valid: boolean;
  history: { at: number; name: string; message: string; ok: boolean }[];
  project: boolean;
  steam: string;
  cache: string | null;
  network: { host: string; ms: number; status: number }[];
  canApply: boolean;
};
export type Action =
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
  | "mod"
  | "toggle"
  | "install"
  | "change"
  | "remove"
  | "restore"
  | "llc"
  | "preload"
  | "network"
  | "extract"
  | "launch"
  | "diagnose";
export const request = <T>(
  action: Action,
  args: Record<string, unknown> = {},
) => invoke<T>("execute", { action, args });
export const task = (cancel = false) =>
  invoke<{ stage: string; percent: number; cancel: boolean } | null>("task", {
    cancel,
  });
export const titles: Record<Action, string> = {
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
  mod: "导入模组",
  toggle: "更改模组",
  install: "部署语言包",
  change: "切换语言包",
  remove: "卸载语言包",
  restore: "恢复配置",
  llc: "获取零协会汉化",
  preload: "预下载原文",
  network: "网络诊断",
  extract: "提取 TextAsset",
  launch: "启动游戏",
  diagnose: "环境诊断",
};
