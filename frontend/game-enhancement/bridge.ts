import { invoke } from "@tauri-apps/api/core";

export type HiddenGroups = Record<
  "hud" | "status" | "clash" | "total_damage" | "presentation_frame",
  boolean
>;
export type DisplayOptions = {
  E01: boolean;
  E02: number;
  E03: boolean;
  E04: number | null;
  E07: HiddenGroups;
  E08: boolean;
  M01: boolean;
};

type SwitchId =
  | "M07"
  | "M09"
  | "M14"
  | "M15"
  | "M16"
  | "M18"
  | "M25"
  | "A12"
  | "A30";
type NumberId =
  | "M02"
  | "M04"
  | "M05"
  | "M11"
  | "M12"
  | "M21"
  | "M22"
  | "M24"
  | "A29";
type SelectId = "M06" | "A11";
export type ModsOptions = Record<SwitchId, boolean> &
  Record<NumberId, { enabled: boolean; value: number }> &
  Record<SelectId, 0 | 1 | 2>;

export type Counts = [number, number, number, number];
export type Mode =
  | { mode: "off" }
  | { mode: "auto" }
  | { mode: "manual"; counts: Counts; window_ms: number; jitter_ms: number };
export type DomainId =
  | "X02-in"
  | "X02-battle"
  | "X02-settle"
  | "X02-stage"
  | "X02-rpg"
  | "X02-other";
export type SecurityOptions = { X01: Mode } & Record<DomainId, boolean>;
export type Options = {
  display: DisplayOptions;
  mods: ModsOptions;
  security: SecurityOptions;
};
// Draft IDs are optional, but each included ID replaces its entire value.
export type OptionsDraft = { [K in keyof Options]?: Partial<Options[K]> };

type Ally = { ally: number };
export type Unit = Ally | { enemy: number };
export type Target = Unit | "team";
export type Targets = {
  selected: Unit | null;
  allies: number;
  enemies: number;
};
export type Action =
  | { id: "M08" | "M19" | "M23" | "A07" | "A31" }
  | { id: "M13" | "M17" | "M20"; value: number }
  | { id: "M10"; target: Ally | "team"; value: number }
  | { id: "A17"; target: Ally | "team" }
  | { id: "A18" | "A19"; target: Ally; value: number }
  | { id: "A20"; target: Ally }
  | { id: "A21"; target: Unit }
  | {
      id: "A24";
      target: Ally;
      name: string;
      stacks: number;
      turns: number;
      rounds: number;
    }
  | { id: "A25"; target: Unit; name: string };
export type ApplyRequest = {
  generation: number;
  draft: OptionsDraft;
  actions: Action[];
  confirmed: boolean;
};

type Numeric = {
  kind: "number";
  min: number;
  max: number;
  default: number;
  step?: number;
  initial?: number;
};
type Parameter = { key: string; title: string } & (
  | Numeric
  | { kind: "text"; default: string; allow_empty: boolean }
);
type Descriptor = { key: string; title: string; group: string; risk: string };
export type ActionItem = Descriptor & {
  id: Action["id"];
  kind: "action";
  target: "ally" | "ally_or_team" | "any" | null;
  params: Parameter[];
};
export type Setting = Descriptor &
  (
    | { id: SwitchId; kind: "switch"; default: boolean }
    | ({ id: NumberId; unit?: string; presets?: number[] } & Numeric)
    | {
        id: SelectId;
        kind: "select";
        default: number;
        choices: { value: number; title: string; supported: boolean }[];
      }
  );
export type Mod = Setting | ActionItem;
export type DisplayItem = {
  id: keyof DisplayOptions;
  title: string;
  description: string;
};
export type Domain = { id: DomainId; title: string; description: string };
export type FeatureId = DisplayItem["id"] | Mod["id"] | keyof SecurityOptions;
type CoverageRow = {
  mod_id: Mod["id"];
  mod_title: string;
  fields: string[];
  sanitize: string;
  status: "covered" | "partial" | "uncovered" | "na";
  evidence: string;
};
export type Receipt = {
  error: string | null;
  hits: number;
  value: unknown;
  message: string | null;
};
export type FieldError = { field: string; message: string };
export type CommandError = {
  code: string;
  message: string;
  fields: FieldError[];
  status: number | null;
};
export type Active = { generation: number; options: Options };
export type Page = {
  environment: {
    gameDir: string;
    gameValid: boolean;
    gamePid: number | null;
    gameAssemblySha256: string | null;
    loaders: { name: string; exists: boolean; loaded: boolean | null }[];
    nativeAvailable: boolean;
    nativeEmbedded: boolean;
    nativePath: string | null;
    errors: CommandError[];
  };
  realEnabled: boolean;
  revocation: number;
  saved: Options;
  session: {
    phase:
      | "notRunning"
      | "waitingConsent"
      | "waitingForLoader"
      | "waitingForMode"
      | "connecting"
      | "connected"
      | "paused"
      | "stopping"
      | "stopped"
      | "failed";
    active: Active | null;
    feedback: {
      receipts: Partial<Record<FeatureId, Receipt>>;
      targets: Targets;
      security: {
        counts: Counts | null;
        window_ms: number | null;
        jitter_ms: number | null;
      };
    };
    error: CommandError | null;
    stopErrors: CommandError[];
    restoreReceived: boolean;
  };
  hotkey: {
    enabled: boolean;
    registered: boolean;
    combination: string;
    reason: string | null;
    lastTriggeredAt: number | null;
  };
  mods: Mod[];
  security: { domains: Domain[]; rows: CoverageRow[] };
  enhancements: DisplayItem[];
  skillZoomOnPercent: number;
  hints: string[];
  errors: CommandError[];
};

export const enhancement = {
  state: () => invoke<Page>("game_enhancement_state"),
  preflight: () => invoke<Page>("game_enhancement_preflight"),
  save: (
    args:
      | { draft: OptionsDraft; revocation: number; gameDir: string }
      | { realEnabled: boolean; gameDir?: string },
  ) => invoke<Page>("game_enhancement_save", args),
  apply: (request: ApplyRequest) =>
    invoke<Page>("game_enhancement_apply", { request }),
  pause: (paused: boolean) =>
    invoke<Page>("game_enhancement_pause", { paused }),
  stop: () => invoke<Page>("game_enhancement_stop"),
  clearSafety: () => invoke<Page>("game_enhancement_clear_safety"),
  hotkey: (enabled?: boolean) =>
    invoke<Page>("game_enhancement_hotkey", { enabled }),
};
