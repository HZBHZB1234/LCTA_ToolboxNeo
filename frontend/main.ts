import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import "./services.css";
import Launcher from "./Launcher.vue";
import { appWindow } from "./window";

if (
  import.meta.env.DEV &&
  location.hash === "#mirror" &&
  !("__TAURI_INTERNALS__" in window)
) {
  await import("./mirror/preview");
}

createApp(appWindow?.label === "launcher" ? Launcher : App).mount("#app");
