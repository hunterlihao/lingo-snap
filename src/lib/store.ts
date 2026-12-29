// 全局响应式配置状态（主窗口各面板共享）
import { ref } from "vue";
import * as api from "./api";
import type { AppConfig } from "./types";

export const config = ref<AppConfig | null>(null);

/** 从后端重新加载配置 */
export async function refreshConfig(): Promise<AppConfig> {
  config.value = await api.getConfig();
  return config.value;
}

/** 保存配置，返回快捷键注册告警列表 */
export async function persistConfig(next: AppConfig): Promise<string[]> {
  const warns = await api.saveConfig(next);
  config.value = await api.getConfig();
  return warns;
}

/** 当前生效的供应商 */
export function activeProfile(cfg: AppConfig | null) {
  if (!cfg) return undefined;
  return cfg.profiles.find((p) => p.id === cfg.active_profile_id) ?? cfg.profiles[0];
}

/** 生成新的请求 id */
export function newRequestId(): string {
  return Math.random().toString(36).slice(2, 10) + Date.now().toString(36);
}
