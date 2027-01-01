import { h } from "vue";
import { Gamepad2 } from "lucide-vue-next";

function logo(path: string) {
  return () =>
    h("svg", { viewBox: "0 0 24 24", fill: "currentColor" }, [
      h("path", { d: path }),
    ]);
}

export const providers = {
  steam: { name: "Steam", icon: Gamepad2 },
  google: {
    name: "Google",
    icon: logo(
      "M22.35 12.22c0-.75-.07-1.47-.2-2.17H12v4.11h5.8a5 5 0 0 1-2.16 3.27 6.36 6.36 0 0 1-3.64 1.05 6.48 6.48 0 0 1 0-12.96 5.81 5.81 0 0 1 4.17 1.63l3.07-3.07A10.37 10.37 0 0 0 12 1.27a10.73 10.73 0 1 0 0 21.46c6.22 0 10.35-4.33 10.35-10.51Z",
    ),
  },
  apple: {
    name: "Apple",
    icon: logo(
      "M16.95 1c.14 1.29-.48 2.63-1.28 3.58-.88 1.02-2.2 1.73-3.47 1.6-.18-1.26.45-2.63 1.25-3.5C14.3 1.71 15.75 1.05 16.95 1ZM20.8 8.3c-1.63.99-2.48 2.43-2.48 4.26 0 2.24 1.35 3.91 3.09 4.59-.4 1.22-1.03 2.45-1.83 3.59-1.06 1.47-1.98 2.26-3.19 2.26-1.46 0-2.07-.92-3.9-.92-1.78 0-2.58.92-3.93.92-1.18 0-2.24-1.07-3.19-2.43-1.74-2.5-2.77-5.38-2.77-7.94 0-3.94 2.6-6.44 5.58-6.44 1.58 0 2.97 1.02 4.03 1.02.99 0 2.66-1.11 4.49-1.11 1.48 0 3.15.71 4.1 2.2Z",
    ),
  },
};
export type Provider = keyof typeof providers;

export function providerName(id?: string) {
  if (!id) return providers.steam.name;
  return Object.hasOwn(providers, id)
    ? providers[id as Provider].name
    : "未知方式";
}

export function canLogin(id: Provider, available?: string[]) {
  return id === "steam" || !!available?.includes(id);
}
