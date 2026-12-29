import { createApp } from "vue";
import { appWindow } from "./window";
import App from "./App.vue";
import Launcher from "./Launcher.vue";
import "./style.css";
import "./pages.css";
import "./services.css";
import "./studio/studio.css";
import "./motion.css";
import "./workflow.css";

const preference = (window as any).__NEO_THEME__;
document.documentElement.dataset.mode =
  preference === "dark" ||
  (preference === "system" &&
    matchMedia("(prefers-color-scheme: dark)").matches)
    ? "dark"
    : "light";
const isLauncher = appWindow?.label === "launcher";
createApp(isLauncher ? Launcher : App).mount("#app");
