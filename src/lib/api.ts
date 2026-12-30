// 封装后端 Tauri 命令
import { invoke } from "@tauri-apps/api/core";
import type {
  AppConfig,
  AppInfo,
  HistoryItem,
  ImageReq,
  OverlayInit,
  PickCandidate,
  PickResult,
  PopupInit,
  Profile,
  TranslateReq,
  UsageStats,
} from "./types";

// 配置
export const getConfig = () => invoke<AppConfig>("get_config");
export const saveConfig = (cfg: AppConfig) => invoke<string[]>("save_config", { cfg });

// 翻译
export const translateText = (req: TranslateReq) => invoke<void>("translate_text", { req });
export const translateImage = (req: ImageReq) => invoke<void>("translate_image", { req });
export const cancelTranslate = (requestId: string) =>
  invoke<void>("cancel_translate", { requestId });

// 模型
export const listModels = (profile: Profile) => invoke<string[]>("list_models", { profile });
export const testProfile = (profile: Profile) => invoke<number>("test_profile", { profile });

// 划词
export const getSelectedText = () => invoke<string>("get_selected_text");

// 截图
export const overlayInit = () => invoke<OverlayInit>("overlay_init");
export const overlayReady = () => invoke<void>("overlay_ready");
export const getPopupInit = () => invoke<PopupInit | null>("get_popup_init");
export const finishSelection = (payload: {
  sessionId: string;
  monitorIndex: number;
  x: number;
  y: number;
  width: number;
  height: number;
}) => invoke<void>("finish_selection", payload);
export const cancelScreenshot = () => invoke<void>("cancel_screenshot");

// 历史
export const listHistory = () => invoke<HistoryItem[]>("list_history");
export const deleteHistory = (id: string) => invoke<void>("delete_history", { id });
export const clearHistory = () => invoke<void>("clear_history");
export const toggleHistoryFavorite = (id: string) =>
  invoke<boolean>("toggle_history_favorite", { id });
export const exportHistory = (
  items: HistoryItem[],
  format: "md" | "csv" | "json" = "md"
) => invoke<string | null>("export_history", { items, format });
export const retranslateCrop = (cropFile: string) =>
  invoke<void>("retranslate_crop", { cropFile });
export const deleteHistoryBatch = (ids: string[]) =>
  invoke<number>("delete_history_batch", { ids });

// 术语表
export const addGlossary = (from: string, to: string) =>
  invoke<number>("add_glossary", { from, to });

// 截图窗口探测
export const pickCandidatesAt = (
  px: number,
  py: number,
  mon: { x: number; y: number; width: number; height: number }
) =>
  invoke<PickResult | null>("pick_candidates_at", {
    px,
    py,
    monX: mon.x,
    monY: mon.y,
    monW: mon.width,
    monH: mon.height,
  });

// 异步查询光标处 UIA 控件候选（由内到外，超时返回空）
export const pickControlsAt = (
  px: number,
  py: number,
  mon: { x: number; y: number; width: number; height: number },
  hwnd: number,
  contentHwnd: number
) =>
  invoke<PickCandidate[]>("pick_controls_at", {
    px,
    py,
    hwnd,
    contentHwnd,
    monX: mon.x,
    monY: mon.y,
    monW: mon.width,
    monH: mon.height,
  });

// 窗口与杂项
export const hidePopup = () => invoke<void>("hide_popup");
export const resizePopup = (height: number) => invoke<void>("resize_popup", { height });
export const setPopupPinned = (pinned: boolean) => invoke<void>("set_popup_pinned", { pinned });
export const showMain = () => invoke<void>("show_main");
export const copyText = (text: string) => invoke<void>("copy_text", { text });
export const openConfigDir = () => invoke<void>("open_config_dir");
export const openLogsDir = () => invoke<void>("open_logs_dir");
export const ocrLanguages = () => invoke<string[]>("ocr_languages");
export const speak = (text: string) => invoke<void>("speak", { text });
export const stopSpeak = () => invoke<void>("stop_speak");
export const listTtsVoices = () => invoke<string[]>("list_tts_voices");
export const readLogs = (limit?: number) => invoke<string>("read_logs", { limit });
export const exportDiagnostics = () => invoke<string | null>("export_diagnostics");
export const getAppInfo = () => invoke<AppInfo>("get_app_info");
export const exportConfig = () => invoke<string | null>("export_config");
export const importConfig = () => invoke<string[] | null>("import_config");
export const getUsageStats = () => invoke<UsageStats>("get_usage_stats");
export const clearUsageStats = () => invoke<void>("clear_usage_stats");
