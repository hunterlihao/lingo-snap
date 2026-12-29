// 主题应用：浅色 / 深色 / 跟随系统
import type { ThemeMode } from "./types";

let mediaQuery: MediaQueryList | null = null;
let mediaHandler: (() => void) | null = null;

function systemPrefersDark(): boolean {
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function resolveTheme(mode: ThemeMode): "light" | "dark" {
  if (mode === "dark") return "dark";
  if (mode === "system") return systemPrefersDark() ? "dark" : "light";
  return "light";
}

export function applyTheme(mode: ThemeMode): void {
  document.documentElement.dataset.theme = resolveTheme(mode);
  if (mediaQuery && mediaHandler) {
    mediaQuery.removeEventListener("change", mediaHandler);
    mediaQuery = null;
    mediaHandler = null;
  }
  if (mode === "system") {
    mediaQuery = window.matchMedia("(prefers-color-scheme: dark)");
    mediaHandler = () => {
      document.documentElement.dataset.theme = mediaQuery?.matches ? "dark" : "light";
    };
    mediaQuery.addEventListener("change", mediaHandler);
  }
}
