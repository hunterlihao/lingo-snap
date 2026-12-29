<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { ElMessage, ElMessageBox } from "element-plus";
import { ChatLineSquare, Cpu, DataAnalysis, Setting, Timer } from "@element-plus/icons-vue";
import type { UnlistenFn } from "@tauri-apps/api/event";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import { persistConfig, refreshConfig } from "../lib/store";
import { applyTheme } from "../lib/theme";
import { LANG_OPTIONS, POPUP_FONT_SCALE_OPTIONS, STYLE_OPTIONS, THEME_OPTIONS } from "../lib/types";
import type { AppConfig, Profile, Protocol, UsageBucket, UsageStats } from "../lib/types";
import HotkeyInput from "./HotkeyInput.vue";
import LogViewerDialog from "./LogViewerDialog.vue";
import ProfileEditor from "./ProfileEditor.vue";

type Section = "general" | "models" | "translate" | "hotkeys" | "usage";

const SECTION_TITLE: Record<Section, string> = {
  general: "通用设置",
  models: "模型",
  translate: "翻译设置",
  hotkeys: "全局快捷键",
  usage: "用量统计",
};

const section = ref<Section>("general");
const form = ref<AppConfig | null>(null);
const editingId = ref("");
const saving = ref(false);
const ocrLangs = ref<string[]>([]);
const appInfo = ref<{ exe_dir: string; version: string } | null>(null);
const logVisible = ref(false);
const diagExporting = ref(false);
const cfgExporting = ref(false);
const ttsVoices = ref<string[]>([]);
const usage = ref<UsageStats | null>(null);
// 窗口吸附排除进程的输入文本（逗号分隔），保存时拆分为列表
const excludeProcsText = ref("");
let unlistenCfg: UnlistenFn | null = null;
// 最近一次加载/保存后的快捷键配置，用于提示是否真正改动了快捷键
let loadedHotkeys = "";

const sectionTitle = computed(() => SECTION_TITLE[section.value]);

const sourceLangOptions = computed(() => [{ value: "auto", label: "自动检测" }, ...LANG_OPTIONS]);

const ttsVoiceOptions = computed(() => [
  { value: "", label: "系统默认" },
  ...ttsVoices.value.map((v) => ({ value: v, label: v })),
]);

function emptyBucket(): UsageBucket {
  return {
    requests: 0,
    input_chars: 0,
    output_chars: 0,
    est_tokens: 0,
    input_tokens: 0,
    output_tokens: 0,
  };
}

function addBucket(acc: UsageBucket, b: UsageBucket) {
  acc.requests += b.requests;
  acc.input_chars += b.input_chars;
  acc.output_chars += b.output_chars;
  acc.est_tokens += b.est_tokens;
  acc.input_tokens += b.input_tokens || 0;
  acc.output_tokens += b.output_tokens || 0;
}

const priceMap = computed(() => {
  const map: Record<string, { in: number; out: number }> = {};
  (form.value?.profiles ?? []).forEach((p) => {
    map[p.name] = { in: p.input_price || 0, out: p.output_price || 0 };
  });
  return map;
});

function costOf(name: string, inputTokens: number, outputTokens: number): number {
  const price = priceMap.value[name];
  if (!price) return 0;
  return (inputTokens / 1_000_000) * price.in + (outputTokens / 1_000_000) * price.out;
}

function formatCost(n: number): string {
  if (!n || n <= 0) return "0.00";
  if (n < 0.01) return n.toFixed(4);
  return n.toFixed(2);
}

const todayKey = computed(() => {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
});

const usageToday = computed(() => {
  const acc = emptyBucket();
  const profiles = usage.value?.days[todayKey.value];
  if (profiles) {
    Object.values(profiles).forEach((b) => addBucket(acc, b));
  }
  return acc;
});

function sumUsageRange(days: number): UsageBucket {
  const acc = emptyBucket();
  if (!usage.value) return acc;
  const cutoff = days > 0 ? Date.now() - days * 86400000 : 0;
  for (const [date, profiles] of Object.entries(usage.value.days)) {
    if (cutoff > 0) {
      const t = new Date(`${date}T00:00:00`).getTime();
      if (Number.isNaN(t) || t < cutoff) continue;
    }
    Object.values(profiles).forEach((b) => addBucket(acc, b));
  }
  return acc;
}

const usage7d = computed(() => sumUsageRange(7));
const usageTotal = computed(() => sumUsageRange(0));

function sumCostRange(days: number): number {
  if (!usage.value) return 0;
  const cutoff = days > 0 ? Date.now() - days * 86400000 : 0;
  let total = 0;
  for (const [date, profiles] of Object.entries(usage.value.days)) {
    if (cutoff > 0) {
      const t = new Date(`${date}T00:00:00`).getTime();
      if (Number.isNaN(t) || t < cutoff) continue;
    }
    for (const [name, b] of Object.entries(profiles)) {
      total += costOf(name, b.input_tokens || 0, b.output_tokens || 0);
    }
  }
  return total;
}

const usageCostToday = computed(() => {
  const profiles = usage.value?.days[todayKey.value];
  if (!profiles) return 0;
  let total = 0;
  for (const [name, b] of Object.entries(profiles)) {
    total += costOf(name, b.input_tokens || 0, b.output_tokens || 0);
  }
  return total;
});
const usageCost7d = computed(() => sumCostRange(7));
const usageCostTotal = computed(() => sumCostRange(0));

const usageByProfile = computed(() => {
  const map: Record<string, UsageBucket> = {};
  if (usage.value) {
    for (const profiles of Object.values(usage.value.days)) {
      for (const [name, b] of Object.entries(profiles)) {
        if (!map[name]) map[name] = emptyBucket();
        addBucket(map[name], b);
      }
    }
  }
  return Object.entries(map)
    .map(([name, b]) => ({
      name,
      ...b,
      cost: costOf(name, b.input_tokens || 0, b.output_tokens || 0),
    }))
    .sort((a, b) => b.est_tokens - a.est_tokens);
});

const usageRecentDays = computed(() => {
  if (!usage.value) return [];
  return Object.entries(usage.value.days)
    .sort((a, b) => b[0].localeCompare(a[0]))
    .slice(0, 7)
    .map(([date, profiles]) => {
      const acc = emptyBucket();
      Object.values(profiles).forEach((b) => addBucket(acc, b));
      return { date, ...acc };
    });
});

/** 最近 7 个自然日（含今天，从早到晚）的用量趋势 */
const trendDays = computed(() => {
  const out: { date: string; label: string; tokens: number; requests: number }[] = [];
  const base = new Date();
  base.setHours(0, 0, 0, 0);
  for (let i = 6; i >= 0; i--) {
    const d = new Date(base.getTime());
    d.setDate(d.getDate() - i);
    const pad = (n: number) => String(n).padStart(2, "0");
    const key = `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
    const profiles = usage.value?.days[key];
    let tokens = 0;
    let requests = 0;
    if (profiles) {
      for (const b of Object.values(profiles)) {
        tokens += b.est_tokens || 0;
        requests += b.requests || 0;
      }
    }
    out.push({ date: key, label: `${d.getMonth() + 1}-${pad(d.getDate())}`, tokens, requests });
  }
  return out;
});

const trendMax = computed(() => Math.max(1, ...trendDays.value.map((d) => d.tokens)));

watch(
  () => form.value?.ui.theme,
  (mode) => {
    if (mode) applyTheme(mode);
  }
);

watch(section, (s) => {
  if (s === "usage") void loadUsage();
});

async function refreshForm() {
  const cfg = await refreshConfig();
  const next = JSON.parse(JSON.stringify(cfg)) as AppConfig;
  form.value = next;
  excludeProcsText.value = (next.ui.snap_exclude_procs || []).join(", ");
  loadedHotkeys = JSON.stringify(cfg.hotkeys);
  if (next.ui.theme) applyTheme(next.ui.theme);
  if (!next.profiles.some((p) => p.id === editingId.value)) {
    editingId.value = "";
  }
}

onMounted(async () => {
  await refreshForm();
  try {
    ocrLangs.value = await api.ocrLanguages();
  } catch {
    ocrLangs.value = [];
  }
  try {
    appInfo.value = await api.getAppInfo();
  } catch {
    appInfo.value = null;
  }
  try {
    ttsVoices.value = await api.listTtsVoices();
  } catch {
    ttsVoices.value = [];
  }
  unlistenCfg = await onEvent<void>(EVT.configChanged, () => {
    void refreshForm();
  });
});

onUnmounted(() => {
  unlistenCfg?.();
});

function genId(): string {
  return `p-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

function addProfile() {
  if (!form.value) return;
  const p: Profile = {
    id: genId(),
    name: "新供应商",
    protocol: "openai",
    base_url: "https://api.openai.com/v1",
    api_key: "",
    model: "gpt-4o-mini",
    temperature: 0.3,
    max_tokens: 335872,
    vision: false,
    vision_model: "",
    input_price: 0,
    output_price: 0,
  };
  form.value.profiles.push(p);
  editingId.value = p.id;
}

function toggleEdit(p: Profile) {
  editingId.value = editingId.value === p.id ? "" : p.id;
}

function cloneProfile(p: Profile) {
  if (!form.value) return;
  const copy: Profile = JSON.parse(JSON.stringify(p));
  copy.id = genId();
  copy.name = `${copy.name} 副本`;
  form.value.profiles.push(copy);
  editingId.value = copy.id;
}

async function removeProfile(p: Profile) {
  if (!form.value) return;
  if (form.value.profiles.length <= 1) {
    ElMessage.warning("至少保留一个供应商");
    return;
  }
  try {
    await ElMessageBox.confirm(`确定删除供应商“${p.name || "未命名"}”吗？`, "删除供应商", {
      confirmButtonText: "删除",
      cancelButtonText: "取消",
      type: "warning",
    });
  } catch {
    return;
  }
  form.value.profiles = form.value.profiles.filter((x) => x.id !== p.id);
  if (editingId.value === p.id) editingId.value = "";
  if (form.value.active_profile_id === p.id) {
    form.value.active_profile_id = form.value.profiles[0]?.id ?? "";
  }
}

function setActive(id: string) {
  if (!form.value) return;
  form.value.active_profile_id = id;
  ElMessage.success("已设为当前供应商，记得保存设置");
}

function parseProcList(text: string): string[] {
  const out: string[] = [];
  for (const raw of text.split(/[,，;；\s]+/)) {
    const name = raw.trim();
    if (name && !out.includes(name)) out.push(name);
  }
  return out;
}

async function save() {
  if (!form.value) return;
  const hotkeysChanged = JSON.stringify(form.value.hotkeys) !== loadedHotkeys;
  saving.value = true;
  try {
    const payload = JSON.parse(JSON.stringify(form.value)) as AppConfig;
    payload.ui.snap_exclude_procs = parseProcList(excludeProcsText.value);
    const warns = await persistConfig(payload);
    if (warns.length) {
      warns.forEach((w) => ElMessage.warning({ message: w, duration: 5000 }));
    } else {
      ElMessage.success(hotkeysChanged ? "已保存，快捷键已生效" : "已保存");
    }
    const cfg = await refreshConfig();
    const next = JSON.parse(JSON.stringify(cfg)) as AppConfig;
    form.value = next;
    excludeProcsText.value = (next.ui.snap_exclude_procs || []).join(", ");
    loadedHotkeys = JSON.stringify(next.hotkeys);
    if (!next.profiles.some((p) => p.id === editingId.value)) {
      editingId.value = "";
    }
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

async function openDir(kind: "config" | "logs") {
  try {
    if (kind === "config") await api.openConfigDir();
    else await api.openLogsDir();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function exportDiag() {
  diagExporting.value = true;
  try {
    const path = await api.exportDiagnostics();
    if (!path) return; // 用户取消
    ElMessage.success({ message: `诊断信息已导出：${path}`, duration: 4000 });
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    diagExporting.value = false;
  }
}

async function exportConfigFile() {
  if (cfgExporting.value) return;
  cfgExporting.value = true;
  try {
    const path = await api.exportConfig();
    if (!path) return; // 用户取消
    ElMessage.success({
      message: `配置已导出：${path}（包含 API Key，请妥善保管）`,
      duration: 5000,
    });
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    cfgExporting.value = false;
  }
}

async function importConfigFile() {
  try {
    await ElMessageBox.confirm(
      "导入将覆盖当前全部设置与供应商配置，确定继续吗？",
      "导入配置",
      { confirmButtonText: "导入", cancelButtonText: "取消", type: "warning" }
    );
  } catch {
    return;
  }
  try {
    const warns = await api.importConfig();
    if (warns === null) return; // 用户取消选择文件
    warns.forEach((w) => ElMessage.warning({ message: w, duration: 5000 }));
    if (!warns.length) ElMessage.success("配置已导入并生效");
    await refreshForm();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function loadUsage() {
  try {
    usage.value = await api.getUsageStats();
  } catch {
    usage.value = null;
  }
}

async function clearUsage() {
  try {
    await ElMessageBox.confirm("确定清空全部用量统计吗？", "清空用量统计", {
      confirmButtonText: "清空",
      cancelButtonText: "取消",
      type: "warning",
    });
  } catch {
    return;
  }
  try {
    await api.clearUsageStats();
    await loadUsage();
    ElMessage.success("已清空");
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function protocolLabel(p: Protocol): string {
  if (p === "anthropic") return "Anthropic";
  if (p === "ollama") return "Ollama";
  return "OpenAI 兼容";
}
</script>

<template>
  <div v-if="form" class="settings-root">
    <!-- 左侧导航 -->
    <aside class="settings-nav">
      <div
        class="settings-nav-item"
        :class="{ active: section === 'general' }"
        @click="section = 'general'"
      >
        <el-icon><Setting /></el-icon>
        <span>通用设置</span>
      </div>
      <div
        class="settings-nav-item"
        :class="{ active: section === 'models' }"
        @click="section = 'models'"
      >
        <el-icon><Cpu /></el-icon>
        <span>模型</span>
      </div>
      <div
        class="settings-nav-item"
        :class="{ active: section === 'translate' }"
        @click="section = 'translate'"
      >
        <el-icon><ChatLineSquare /></el-icon>
        <span>翻译设置</span>
      </div>
      <div
        class="settings-nav-item"
        :class="{ active: section === 'hotkeys' }"
        @click="section = 'hotkeys'"
      >
        <el-icon><Timer /></el-icon>
        <span>全局快捷键</span>
      </div>
      <div
        class="settings-nav-item"
        :class="{ active: section === 'usage' }"
        @click="section = 'usage'"
      >
        <el-icon><DataAnalysis /></el-icon>
        <span>用量统计</span>
      </div>
    </aside>

    <!-- 右侧内容 -->
    <section class="settings-content">
      <header class="settings-head">
        <h2 class="settings-title">{{ sectionTitle }}</h2>
        <div class="settings-head-actions">
          <el-button size="small" @click="openDir('config')">打开配置目录</el-button>
          <el-button size="small" type="primary" :loading="saving" @click="save">保存设置</el-button>
        </div>
      </header>

      <!-- 通用设置 -->
      <template v-if="section === 'general'">
        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">常规</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">外观主题</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.ui.theme" size="small" class="set-ctrl">
                  <el-option v-for="t in THEME_OPTIONS" :key="t.value" :label="t.label" :value="t.value" />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">浮窗宽度</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.ui.popup_width"
                  :min="360"
                  :max="800"
                  :step="20"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">浮窗字号</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.ui.popup_font_scale" size="small" class="set-ctrl">
                  <el-option
                    v-for="f in POPUP_FONT_SCALE_OPTIONS"
                    :key="f.value"
                    :label="f.label"
                    :value="f.value"
                  />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">浮窗失焦隐藏</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.hide_on_blur" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">历史记录上限</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.ui.history_limit"
                  :min="20"
                  :max="2000"
                  :step="20"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">历史记录保留天数</div>
                <div class="set-row-desc">超过天数的历史自动清理（收藏不清理），0 表示永久保留</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.ui.history_retention_days"
                  :min="0"
                  :max="3650"
                  :step="30"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">关闭主窗口</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.ui.close_action" size="small" class="set-ctrl">
                  <el-option label="最小化到托盘" value="tray" />
                  <el-option label="退出程序" value="exit" />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">复制即翻译</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.clipboard_watch" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">选中即翻译</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.auto_popup_on_select" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">截图翻译优先视觉模型</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.screenshot_vision_first" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">窗口吸附</div>
                <div class="set-row-desc">截图时自动高亮光标下的窗口/内容区/控件，点击直接选中；关闭后仅拖动框选</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.window_snap" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">窗口吸附排除的进程</div>
                <div class="set-row-desc">这些进程的窗口不参与吸附，多个用逗号分隔，如 chrome.exe, code</div>
              </div>
              <div class="set-row-ctrl">
                <el-input
                  v-model="excludeProcsText"
                  size="small"
                  placeholder="如 chrome.exe, code"
                  class="set-ctrl"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">开机自启</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.autostart" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">划词浮窗在鼠标附近弹出</div>
                <div class="set-row-desc">开启后每次划词翻译都在鼠标附近弹出，不再使用上次拖动位置（关闭则记住上次位置）</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.ui.popup_near_cursor" />
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">语音朗读</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">语速</div>
                <div class="set-row-desc">-10（最慢）~ 10（最快），默认 0</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.tts.rate"
                  :min="-10"
                  :max="10"
                  :step="1"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">音色</div>
              </div>
              <div class="set-row-ctrl">
                <el-select
                  v-model="form.tts.voice"
                  size="small"
                  class="set-ctrl tts-voice-ctrl"
                  clearable
                  placeholder="系统默认"
                >
                  <el-option
                    v-for="v in ttsVoiceOptions"
                    :key="v.value"
                    :label="v.label"
                    :value="v.value"
                  />
                </el-select>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">网络</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">代理地址</div>
              </div>
              <div class="set-row-ctrl">
                <el-input
                  v-model="form.network.proxy"
                  size="small"
                  placeholder="如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080"
                  style="width: 280px"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">请求超时（秒）</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.network.timeout_secs"
                  :min="5"
                  :max="1800"
                  :step="10"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">重试次数</div>
              </div>
              <div class="set-row-ctrl">
                <el-input-number
                  v-model="form.network.max_retries"
                  :min="0"
                  :max="5"
                  :step="1"
                  size="small"
                  controls-position="right"
                  class="set-ctrl"
                />
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">截图与识别</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">系统 OCR 语言</div>
              </div>
              <div class="set-row-ctrl ocr-langs">
                <template v-if="ocrLangs.length">
                  <el-tag v-for="l in ocrLangs" :key="l" size="small" effect="plain">{{ l }}</el-tag>
                </template>
                <el-tag v-else type="warning" size="small">未安装 OCR 语言包</el-tag>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">数据</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">数据目录</div>
                <div class="set-row-desc mono">{{ appInfo?.exe_dir || "exe 同目录" }}</div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" @click="openDir('logs')">打开日志目录</el-button>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">运行日志</div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" @click="logVisible = true">查看日志</el-button>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">诊断信息</div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" :loading="diagExporting" @click="exportDiag">导出诊断</el-button>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">导出配置</div>
                <div class="set-row-desc">备份全部设置（含 API Key，请妥善保管）</div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" :loading="cfgExporting" @click="exportConfigFile">
                  导出配置
                </el-button>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">导入配置</div>
                <div class="set-row-desc">从备份文件恢复全部设置（覆盖当前配置）</div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" @click="importConfigFile">导入配置</el-button>
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 模型 -->
      <template v-else-if="section === 'models'">
        <div class="provider-list">
          <div
            v-for="p in form.profiles"
            :key="p.id"
            class="provider-card"
            :class="{ editing: p.id === editingId }"
          >
            <div class="provider-head" @click="toggleEdit(p)">
              <div class="provider-main">
                <span class="provider-name">{{ p.name || "未命名" }}</span>
                <span v-if="p.name !== protocolLabel(p.protocol)" class="provider-chip">
                  {{ protocolLabel(p.protocol) }}
                </span>
                <span class="provider-status" :class="{ on: p.id === form.active_profile_id }">
                  <span class="provider-status-dot"></span>
                  {{ p.id === form.active_profile_id ? "当前使用" : "未启用" }}
                </span>
              </div>
              <div class="provider-actions">
                <el-button size="small" @click.stop="toggleEdit(p)">编辑</el-button>
                <el-button
                  v-if="form.profiles.length > 1"
                  size="small"
                  text
                  type="danger"
                  @click.stop="removeProfile(p)"
                >删除</el-button>
              </div>
            </div>
            <div v-if="p.id === editingId" class="provider-editor">
              <ProfileEditor :profile="p" />
              <div class="provider-editor-foot">
                <el-button size="small" @click="cloneProfile(p)">复制</el-button>
                <el-button
                  v-if="p.id !== form.active_profile_id"
                  size="small"
                  type="primary"
                  @click="setActive(p.id)"
                >设为当前</el-button>
              </div>
            </div>
          </div>
          <button class="provider-add" type="button" @click="addProfile">+ 添加模型提供商</button>
        </div>
      </template>

      <!-- 翻译设置 -->
      <template v-else-if="section === 'translate'">
        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">语言与输出</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">默认源语言</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.translate.source_lang" size="small" class="set-ctrl">
                  <el-option v-for="l in sourceLangOptions" :key="l.value" :label="l.label" :value="l.value" />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">默认目标语言</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.translate.target_lang" size="small" class="set-ctrl">
                  <el-option v-for="l in LANG_OPTIONS" :key="l.value" :label="l.label" :value="l.value" />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">中英双向翻译</div>
                <div class="set-row-desc">源语言为自动检测时：中文译为英文，其他语言译为中文</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.translate.bidirectional" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">流式输出</div>
              </div>
              <div class="set-row-ctrl">
                <el-switch v-model="form.translate.stream" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">翻译风格</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.translate.style" size="small" class="set-ctrl">
                  <el-option v-for="s in STYLE_OPTIONS" :key="s.value" :label="s.label" :value="s.value" />
                </el-select>
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">失败回退供应商</div>
              </div>
              <div class="set-row-ctrl">
                <el-select v-model="form.fallback_profile_id" size="small" class="set-ctrl">
                  <el-option label="不启用" value="" />
                  <el-option
                    v-for="p in form.profiles"
                    :key="p.id"
                    :label="p.name || '未命名'"
                    :value="p.id"
                  />
                </el-select>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">术语表</span>
          </div>
          <div class="settings-group-card">
            <div v-for="(g, idx) in form.translate.glossary" :key="idx" class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">术语 {{ idx + 1 }}</div>
              </div>
              <div class="set-row-ctrl glossary-row">
                <el-input v-model="g.from" size="small" placeholder="原文" style="width: 150px" />
                <span class="glossary-arrow">→</span>
                <el-input v-model="g.to" size="small" placeholder="译文" style="width: 150px" />
                <el-button
                  size="small"
                  text
                  type="danger"
                  @click="form.translate.glossary.splice(idx, 1)"
                >删除</el-button>
              </div>
            </div>
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">添加术语</div>
              </div>
              <div class="set-row-ctrl">
                <el-button
                  size="small"
                  @click="form.translate.glossary.push({ from: '', to: '' })"
                >添加</el-button>
              </div>
            </div>
          </div>
        </div>

        <div v-if="form.translate.style === 'custom'" class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">提示词</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row-stack">
              <div class="set-row-title">系统提示词</div>
              <div class="set-row-ctrl">
                <el-input v-model="form.translate.system_prompt" type="textarea" :rows="3" resize="none" />
              </div>
            </div>

            <div class="set-row-stack">
              <div class="set-row-title">用户提示词</div>
              <div class="set-row-ctrl">
                <el-input v-model="form.translate.user_prompt" type="textarea" :rows="2" resize="none" />
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 全局快捷键 -->
      <template v-else-if="section === 'hotkeys'">
        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">全局快捷键</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">划词翻译</div>
              </div>
              <div class="set-row-ctrl hk-ctrl"><HotkeyInput v-model="form.hotkeys.selection" /></div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">截图翻译</div>
              </div>
              <div class="set-row-ctrl hk-ctrl"><HotkeyInput v-model="form.hotkeys.screenshot_translate" /></div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">截图 OCR</div>
              </div>
              <div class="set-row-ctrl hk-ctrl"><HotkeyInput v-model="form.hotkeys.screenshot_ocr" /></div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">输入翻译</div>
              </div>
              <div class="set-row-ctrl hk-ctrl"><HotkeyInput v-model="form.hotkeys.input" /></div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">剪贴板图片翻译</div>
              </div>
              <div class="set-row-ctrl hk-ctrl">
                <HotkeyInput v-model="form.hotkeys.clipboard_image" />
              </div>
            </div>

            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">重截上次区域</div>
              </div>
              <div class="set-row-ctrl hk-ctrl">
                <HotkeyInput v-model="form.hotkeys.screenshot_repeat" />
              </div>
            </div>
          </div>
        </div>
      </template>

      <!-- 用量统计 -->
      <template v-else>
        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">概览</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">今日</div>
                <div class="set-row-desc">
                  请求 {{ usageToday.requests }} 次 · 估算 {{ usageToday.est_tokens }} tokens ·
                  输入 {{ usageToday.input_chars }} 字 · 输出 {{ usageToday.output_chars }} 字 · 估算费用 ¥{{ formatCost(usageCostToday) }}
                </div>
              </div>
            </div>
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">近 7 天</div>
                <div class="set-row-desc">
                  请求 {{ usage7d.requests }} 次 · 估算 {{ usage7d.est_tokens }} tokens ·
                  输入 {{ usage7d.input_chars }} 字 · 输出 {{ usage7d.output_chars }} 字 · 估算费用 ¥{{ formatCost(usageCost7d) }}
                </div>
              </div>
            </div>
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">累计</div>
                <div class="set-row-desc">
                  请求 {{ usageTotal.requests }} 次 · 估算 {{ usageTotal.est_tokens }} tokens ·
                  输入 {{ usageTotal.input_chars }} 字 · 输出 {{ usageTotal.output_chars }} 字 · 估算费用 ¥{{ formatCost(usageCostTotal) }}
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">近 7 天趋势</span>
          </div>
          <div class="settings-group-card">
            <div v-if="usageTotal.requests === 0" class="set-row">
              <div class="set-row-main">
                <div class="set-row-desc">暂无数据</div>
              </div>
            </div>
            <div v-else class="usage-chart">
              <div v-for="d in trendDays" :key="d.date" class="usage-bar-col">
                <div class="usage-bar-val">{{ d.tokens || "" }}</div>
                <div class="usage-bar-track">
                  <div
                    class="usage-bar-fill"
                    :style="{ height: (d.tokens / trendMax) * 100 + '%' }"
                    :title="`${d.date}：${d.requests} 次 / ${d.tokens} tokens`"
                  />
                </div>
                <div class="usage-bar-label">{{ d.label }}</div>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">按供应商</span>
          </div>
          <div class="settings-group-card">
            <div v-if="!usageByProfile.length" class="set-row">
              <div class="set-row-main">
                <div class="set-row-desc">暂无数据</div>
              </div>
            </div>
            <div v-for="p in usageByProfile" :key="p.name" class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">{{ p.name }}</div>
                <div class="set-row-desc">
                  请求 {{ p.requests }} 次 · 估算 {{ p.est_tokens }} tokens · 输入 {{ p.input_chars }} 字
                  · 输出 {{ p.output_chars }} 字 · 费用 ¥{{ formatCost(p.cost) }}
                </div>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">最近 7 天</span>
          </div>
          <div class="settings-group-card">
            <div v-if="!usageRecentDays.length" class="set-row">
              <div class="set-row-main">
                <div class="set-row-desc">暂无数据</div>
              </div>
            </div>
            <div v-for="d in usageRecentDays" :key="d.date" class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">{{ d.date }}</div>
              </div>
              <div class="set-row-ctrl">
                <span class="set-row-desc">{{ d.requests }} 次 · {{ d.est_tokens }} tokens</span>
              </div>
            </div>
          </div>
        </div>

        <div class="settings-group">
          <div class="settings-group-head">
            <span class="settings-group-label">维护</span>
          </div>
          <div class="settings-group-card">
            <div class="set-row">
              <div class="set-row-main">
                <div class="set-row-title">清空用量统计</div>
                <div class="set-row-desc">
                  token 数为按字符估算值（中文约 1.5 字/token，英文约 4 字符/token）；费用按模型页填写的单价估算，未填写单价按 0 计
                </div>
              </div>
              <div class="set-row-ctrl">
                <el-button size="small" @click="clearUsage">清空统计</el-button>
              </div>
            </div>
          </div>
        </div>
      </template>
    </section>

    <LogViewerDialog v-model="logVisible" />
  </div>
</template>

<style scoped>
.hk-ctrl {
  width: 250px;
}

.glossary-row {
  gap: 6px;
}

.glossary-arrow {
  color: var(--ls-ink-4);
  font-size: 12px;
}

.set-ctrl {
  width: 140px;
}

.tts-voice-ctrl {
  width: 240px;
}

.usage-chart {
  display: flex;
  align-items: flex-end;
  gap: 8px;
  padding: 16px 16px 12px;
  height: 170px;
  box-sizing: border-box;
}

.usage-bar-col {
  flex: 1;
  min-width: 0;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
}

.usage-bar-val {
  font-size: 11px;
  color: var(--ls-ink-3);
  height: 14px;
  line-height: 14px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.usage-bar-track {
  flex: 1;
  width: 100%;
  max-width: 28px;
  display: flex;
  align-items: flex-end;
  background: var(--ls-bg-subtle);
  border-radius: 4px;
  overflow: hidden;
}

.usage-bar-fill {
  width: 100%;
  background: var(--ls-blue);
  border-radius: 4px 4px 0 0;
  transition: height 0.2s var(--ls-ease);
}

.usage-bar-label {
  font-size: 11px;
  color: var(--ls-ink-4);
  white-space: nowrap;
}

.set-ctrl :deep(.el-select__wrapper) {
  padding: 0 8px;
}

.set-ctrl :deep(.el-select__selection) {
  justify-content: center;
}

.set-ctrl :deep(.el-select__selected-item) {
  text-align: center;
}

.set-ctrl :deep(.el-input__inner) {
  text-align: center;
}
</style>
