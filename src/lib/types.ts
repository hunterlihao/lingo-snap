// 与 Rust 侧结构对齐的类型定义

export type Protocol = "openai" | "anthropic" | "ollama";

export interface Profile {
  id: string;
  name: string;
  protocol: Protocol;
  base_url: string;
  api_key: string;
  model: string;
  temperature: number;
  max_tokens: number;
  vision: boolean;
  vision_model: string;
  input_price: number;
  output_price: number;
}

export interface GlossaryEntry {
  from: string;
  to: string;
}

export interface TranslateSettings {
  source_lang: string;
  target_lang: string;
  system_prompt: string;
  user_prompt: string;
  stream: boolean;
  style: string;
  glossary: GlossaryEntry[];
  bidirectional: boolean;
}

export interface NetworkSettings {
  proxy: string;
  timeout_secs: number;
  connect_timeout_secs: number;
  max_retries: number;
}

export interface Hotkeys {
  selection: string;
  screenshot_translate: string;
  screenshot_ocr: string;
  input: string;
  clipboard_image: string;
  screenshot_repeat: string;
}

export interface ScreenshotSettings {
  vision_first: boolean;
}

export interface TtsSettings {
  rate: number;
  voice: string;
}

export type ThemeMode = "light" | "dark" | "system";

export interface UiSettings {
  popup_width: number;
  hide_on_blur: boolean;
  history_limit: number;
  close_action: "tray" | "exit";
  theme: ThemeMode;
  popup_font_scale: number;
  popup_x: number | null;
  popup_y: number | null;
  clipboard_watch: boolean;
  auto_popup_on_select: boolean;
  autostart: boolean;
  onboarded: boolean;
  screenshot_vision_first: boolean;
  popup_near_cursor: boolean;
  history_retention_days: number;
  window_snap: boolean;
  snap_exclude_procs: string[];
}

export interface AppConfig {
  version: number;
  active_profile_id: string;
  profiles: Profile[];
  translate: TranslateSettings;
  hotkeys: Hotkeys;
  screenshot: ScreenshotSettings;
  ui: UiSettings;
  fallback_profile_id: string;
  network: NetworkSettings;
  tts: TtsSettings;
}

export interface HistoryItem {
  id: string;
  ts: number;
  mode: string;
  source: string;
  translation: string;
  from: string;
  to: string;
  profile_name: string;
  ocr_text?: string | null;
  favorite: boolean;
  crop_file?: string | null;
}

export interface TranslateReq {
  request_id: string;
  text: string;
  profile_id?: string;
  target_lang?: string;
  mode?: string;
  crop_id?: string;
}

export interface ImageReq {
  request_id: string;
  crop_id: string;
  profile_id?: string;
  target_lang?: string;
  mode?: string;
}

export interface PickCandidate {
  x: number;
  y: number;
  width: number;
  height: number;
  kind: "window" | "content" | "control";
  label: string;
}

export interface PickResult {
  candidates: PickCandidate[];
  fullscreen: boolean;
  in_titlebar: boolean;
  hwnd: number;
  content_hwnd: number;
}

export interface UsageBucket {
  requests: number;
  input_chars: number;
  output_chars: number;
  est_tokens: number;
  input_tokens: number;
  output_tokens: number;
}

export interface UsageStats {
  days: Record<string, Record<string, UsageBucket>>;
}

export interface ChunkPayload {
  request_id: string;
  delta: string;
}

export interface DonePayload {
  request_id: string;
  text: string;
}

export interface ErrorPayload {
  request_id: string;
  message: string;
}

export interface PopupInit {
  mode: string;
  text: string;
  ocr_text?: string | null;
  crop_id?: string | null;
  use_vision: boolean;
  profile_id: string;
  error?: string | null;
}

export interface OverlayInit {
  session_id: string;
  monitor_index: number;
  file: string;
  x: number;
  y: number;
  width: number;
  height: number;
  mode: string;
  cursor_x: number;
  cursor_y: number;
}

export interface AppInfo {
  exe_dir: string;
  version: string;
}

export const LANG_OPTIONS: { value: string; label: string }[] = [
  { value: "zh-CN", label: "简体中文" },
  { value: "zh-TW", label: "繁體中文" },
  { value: "en", label: "English" },
  { value: "ja", label: "日本語" },
  { value: "ko", label: "한국어" },
  { value: "fr", label: "Français" },
  { value: "de", label: "Deutsch" },
  { value: "es", label: "Español" },
  { value: "ru", label: "Русский" },
  { value: "it", label: "Italiano" },
  { value: "pt", label: "Português" },
  { value: "ar", label: "العربية" },
  { value: "th", label: "ไทย" },
  { value: "vi", label: "Tiếng Việt" },
  { value: "tr", label: "Türkçe" },
  { value: "nl", label: "Nederlands" },
  { value: "pl", label: "Polski" },
  { value: "id", label: "Bahasa Indonesia" },
  { value: "hi", label: "हिन्दी" },
];

export const STYLE_OPTIONS: { value: string; label: string }[] = [
  { value: "custom", label: "自定义提示词" },
  { value: "literal", label: "忠实直译" },
  { value: "natural", label: "自然流畅" },
  { value: "academic", label: "学术严谨" },
  { value: "casual", label: "口语轻松" },
  { value: "code_comment", label: "代码注释" },
];

export const THEME_OPTIONS: { value: ThemeMode; label: string }[] = [
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
  { value: "system", label: "跟随系统" },
];

export const POPUP_FONT_SCALE_OPTIONS: { value: number; label: string }[] = [
  { value: 0.9, label: "小" },
  { value: 1.0, label: "标准" },
  { value: 1.1, label: "大" },
  { value: 1.2, label: "特大" },
];

export const PROTOCOL_OPTIONS: { value: Protocol; label: string; placeholder: string }[] = [
  { value: "openai", label: "OpenAI 兼容（Chat Completions）", placeholder: "如 https://api.openai.com/v1 或 https://api.deepseek.com/v1" },
  { value: "anthropic", label: "Anthropic（Messages API）", placeholder: "如 https://api.anthropic.com" },
  { value: "ollama", label: "Ollama 本地（OpenAI 兼容）", placeholder: "如 http://127.0.0.1:11434" },
];

export const MODE_LABEL: Record<string, string> = {
  text: "输入翻译",
  selection: "划词翻译",
  screenshot: "截图翻译",
  ocr: "截图 OCR",
  clipboard: "剪贴板翻译",
};

export function langLabel(code: string): string {
  if (code === "auto") return "自动检测";
  return LANG_OPTIONS.find((l) => l.value === code)?.label ?? code;
}
