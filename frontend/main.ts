import { createApp } from "vue";
import App from "./App.vue";
import "./style.css";
import "./services.css";
import Launcher from "./Launcher.vue";
import { appWindow } from "./window";

createApp(appWindow?.label === "launcher" ? Launcher : App).mount("#app");
