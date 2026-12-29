// 封装 Tauri 事件监听
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export function onEvent<T>(name: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(name, (event) => handler(event.payload));
}

export const EVT = {
  chunk: "translate://chunk",
  done: "translate://done",
  error: "translate://error",
  popupInit: "popup://init",
  overlayInit: "overlay://init",
  focusInput: "main://focus-input",
  goSettings: "main://go-settings",
  about: "main://about",
  historyChanged: "history://changed",
  configChanged: "config://changed",
} as const;
