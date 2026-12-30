// Vite-only browser preview, never selected by a desktop WebView.
import { mockIPC } from "@tauri-apps/api/mocks";
import { version } from "../../package.json";
import { defaultStyle } from "../bridge";
import { defaults, type View, type Snapshot } from "./bridge";
import { previewEvent } from "./practice";
const app = {
  version,
  config: { theme: "dark", game: "", source: "au", style: defaultStyle() },
  installed: [],
  languages: [],
  history: [],
  network: [],
  fonts: [],
  active: "",
  steam: "",
};
const mode = new URLSearchParams(location.search).get("state");
const simulated =
  mode === "injected" || mode === "unmanaged" || mode === "fault"
    ? mode
    : "idle";
const view: View = {
  installed: true,
  running: simulated !== "idle",
  simulated,
  nativeAvailable: true,
  traces: [],
  risk: { level: "ok", reasons: [] },
  hotkey: {
    enabled: true,
    registered: true,
    conflict: false,
    combo: "Ctrl+Alt+Backspace",
    presses: 0,
  },
  preferences: {
    schema: 1,
    installationId: "preview",
    configRevision: 0,
    display: defaults().display,
  },
  session: null,
};
let count = 0;
mockIPC((cmd, payload) => {
  const p = payload as Record<string, any>;
  if (cmd === "execute") {
    if (p.action === "save") Object.assign(app.config, p.args.config);
    if (["save", "snapshot"].includes(p.action)) return structuredClone(app);
    if (p.action === "ready") return null;
    throw new Error("仅支持离线演练。");
  }
  if (!cmd.startsWith("game_enhancement_")) return null;
  const op = cmd.slice("game_enhancement_".length);
  if (op === "state" || op === "preflight") return structuredClone(view);
  if (op === "save") {
    view.preferences.display = JSON.parse(JSON.stringify(p.display));
    view.preferences.configRevision++;
    return structuredClone(view.preferences);
  }
  if (op === "preview") {
    view.session = {
      sessionId: String(++count),
      phase: "ready",
      revision: 0,
      seq: 0,
      events: 1,
      options: defaults(),
      error: null,
    };
  }
  const s: Snapshot | null = view.session;
  if (!s) return null;
  if (s.phase !== "inert") {
    if (op === "stop") {
      s.phase = "inert";
      s.options = defaults();
      delete s.practice;
    }
    if (op === "apply" || op === "pause") {
      s.options =
        op === "apply"
          ? JSON.parse(JSON.stringify(p.change.options))
          : defaults();
      s.phase = op === "pause" ? "ready" : "active";
      s.practice = s.options.selfCheck
        ? previewEvent(s.practice, p.change?.trial)
        : undefined;
      s.revision++;
    }
    if (op === "session" && s.practice)
      s.practice = previewEvent(s.practice, undefined, 500 * s.options.pace);
    s.seq++;
    s.events++;
  }
  return structuredClone(s);
});
