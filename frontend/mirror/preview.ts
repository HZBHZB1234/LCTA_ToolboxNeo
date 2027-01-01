// Vite-only shell for /#mirror. No desktop IPC or persistent preferences.
import { mockIPC } from "@tauri-apps/api/mocks";
import { defaultStyle } from "../bridge";
import { version } from "../../package.json";

const snapshot = {
  version,
  config: {
    theme: "dark",
    game: "",
    model: "",
    lang: "kr",
    source: "au",
    style: defaultStyle(),
  },
  installed: [],
  languages: [],
  history: [],
  network: [],
  fonts: [],
  memory: 0,
  active: "",
  steam: "",
};

const mirror = {
  phase: "session",
  providers: ["steam", "google", "apple"],
  pendingProvider: "",
  browser: null as { provider: string } | null,
  account: "Dante",
  uid: "83••••392",
  preview: true,
  game: {
    session_status: "ACTIVE",
    auth_provider: "steam",
    can_auto_renew: false,
    automation_paused: false,
    has_binding: true,
    last_verified_at: new Date().toISOString(),
  },
  settings: {
    hosting: true,
    auto: false,
    minimize: false,
    start: false,
    reduced: false,
  } as Record<string, boolean>,
  connected: true,
  compatible: true,
  latency: 32,
  installed: true,
  steam: true,
  running: false,
  stale: false,
};
mockIPC((command, payload) => {
  if (command === "mirror") {
    const { request: r } = payload as {
      request: { action: string; key: string; on: boolean; provider?: string };
    };
    if (r.action === "preference") mirror.settings[r.key] = r.on;
    if (r.action === "disconnect") return null;
    if (r.action === "logout" || r.action === "delete") {
      mirror.phase = "login";
      mirror.account = "";
      mirror.uid = "";
    }
    if (
      r.action === "browser" &&
      (r.provider === "apple" || r.provider === "google")
    ) {
      mirror.pendingProvider = r.provider;
      mirror.browser = { provider: r.provider };
    } else if (r.action === "state" && mirror.browser) {
      mirror.browser = null;
      mirror.phase = "register";
      mirror.uid = "83••••392";
    }
    if (r.action === "steam") {
      mirror.pendingProvider = "steam";
      mirror.phase = "register";
      mirror.uid = "83••••392";
    }
    if (r.action === "cancel") {
      mirror.browser = null;
      mirror.pendingProvider = "";
      mirror.phase = "login";
      mirror.uid = "";
    }
    if (r.action === "register" || r.action === "password") {
      if (r.action === "register") {
        mirror.game.auth_provider = mirror.pendingProvider || "steam";
        mirror.game.can_auto_renew = mirror.game.auth_provider !== "steam";
        mirror.game.automation_paused = mirror.game.can_auto_renew;
      }
      mirror.pendingProvider = "";
      mirror.phase = r.action === "register" ? "welcome" : "session";
      mirror.account = "Dante";
      mirror.uid = "83••••392";
    }
    if (r.action === "finish") mirror.phase = "session";
    if (r.action === "reauth")
      mirror.game.last_verified_at = new Date().toISOString();
    return structuredClone(mirror);
  }
  if (command !== "execute") return null;
  const { action, args } = payload as {
    action: string;
    args: { config?: object };
  };
  if (action === "save") Object.assign(snapshot.config, args.config);
  if (action === "snapshot" || action === "save")
    return structuredClone(snapshot);
  if (action === "ready") return null;
  throw new Error("浏览器预览仅支持镜之种页面，请在桌面端使用此功能。");
});
