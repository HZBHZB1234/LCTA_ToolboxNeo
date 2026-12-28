import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import "./services.css";
import Launcher from "./Launcher.vue";
import { getCurrentWindow } from "@tauri-apps/api/window";
const isLauncher =
  typeof window !== "undefined" &&
  !!(window as any).__TAURI_INTERNALS__?.metadata?.currentWindow &&
  getCurrentWindow().label === "launcher";
createApp(isLauncher ? Launcher : App).mount("#app");
