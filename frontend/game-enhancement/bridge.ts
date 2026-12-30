import { invoke } from "@tauri-apps/api/core";
import type { Practice } from "./practice";
import { defaultMods, type Mods } from "./mods";
import {
  defaultSecurity,
  type Security,
  type SecurityStatus,
} from "./security";

export type Display = { precise: boolean; shake: number };
export type Options = {
  features?: Features;
  display: Display;
  pace: number;
  selfCheck: boolean;
  /** Real modification controls; absent in older fixtures means all off. */
  mods?: Mods;
  /** Security controls; absent in older fixtures means all off. */
  security?: Security;
};
export type Features = {
  lockZoom?: boolean;
  zoomPercent?: number | null;
  combine?: boolean;
  shop?: boolean;
  hud?: number;
  autoFps?: boolean;
  units?: boolean;
  markers?: number;
  minimap?: boolean;
  battle?: boolean;
  cards?: boolean;
  buffs?: boolean;
  keywords?: boolean;
  keywordFilter?: number[];
  inventory?: boolean;
  exploration?: boolean;
};
export type Panel = {
  gift?: {
    shop: boolean;
    name: string;
    level: number;
    tier: number;
    description: string;
  };
  unit?: {
    id: number;
    faction: number;
    hp: number;
    max_hp: number;
    sp: number;
    max_sp: number;
    shield?: number;
    speed?: number;
    age_ms: number;
  };
  turn?: number;
  buffs?: { name: string; stack: number; turn: number }[];
  inventory?: [number, number][];
  keywords?: string[];
  exploration?: string;
  map?: { x: number; y: number; kind: number }[];
};
export type Snapshot = {
  practice?: Practice;
  feedback?: {
    receipts: Record<string, { error: string | null; hits: number; value?: number }>;
    panel: Panel;
    mods?: {
      timeScale?: number;
      selectedUnit?: number;
      allies?: number;
      enemies?: number;
      note?: string;
    };
    security?: SecurityStatus;
  };
  sessionId: string;
  seq: number;
  revision: number;
  events: number;
  phase: "loading" | "ready" | "active" | "stopping" | "inert" | "fault";
  options: Options;
  error: string | null;
};
export type Preferences = {
  schema: number;
  installationId: string;
  configRevision: number;
  display: Display;
};
export type Risk = {
  level: "ok" | "caution" | "blocked";
  reasons: string[];
};
export type HotkeyStatus = {
  enabled: boolean;
  registered: boolean;
  conflict: boolean;
  combo: string;
  presses: number;
  lastError?: string | null;
};
export type View = {
  realEnabled?: boolean;
  real?: {
    sessionId: string;
    active: boolean;
    stage: string;
    error?: string;
    notice?: string | null;
  };
  installed: boolean;
  running: boolean;
  traces: string[];
  nativeAvailable: boolean;
  preferences: Preferences;
  session: Snapshot | null;
  risk?: Risk;
  hotkey?: HotkeyStatus;
  // Only provided by browser simulations.
  simulated?: "idle" | "unmanaged" | "injected" | "fault";
};
export const defaults = (): Options => ({
  display: { precise: false, shake: 100 },
  pace: 1,
  selfCheck: false,
  mods: defaultMods(),
  security: defaultSecurity(),
});
export function call<T>(name: string, args: Record<string, unknown> = {}) {
  return invoke<T>("game_enhancement_" + name, args);
}
