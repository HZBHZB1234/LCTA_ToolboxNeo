import { createApp } from "vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
import App from "./App.vue";
import Launcher from "./Launcher.vue";
import "./style.css";
import "./pages.css";
import "./services.css";
import "./studio/studio.css";
import "./motion.css";

const preference = (window as any).__NEO_THEME__;
document.documentElement.dataset.mode =
  preference === "dark" ||
  (preference === "system" &&
    matchMedia("(prefers-color-scheme: dark)").matches)
    ? "dark"
    : "light";
const isLauncher =
  !!(window as any).__TAURI_INTERNALS__?.metadata?.currentWindow &&
  getCurrentWindow().label === "launcher";
createApp(isLauncher ? Launcher : App).mount("#app");
