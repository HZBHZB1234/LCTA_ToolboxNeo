import { getCurrentWindow } from "@tauri-apps/api/window";

// Browser previews have no native window, even when the data bridge is mocked.
export const appWindow = (window as any).__TAURI_INTERNALS__?.metadata
  ?.currentWindow
  ? getCurrentWindow()
  : undefined;
