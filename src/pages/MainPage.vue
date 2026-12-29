<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import { ChatLineSquare, Clock, Setting } from "@element-plus/icons-vue";
import TranslatePanel from "../components/TranslatePanel.vue";
import HistoryPanel from "../components/HistoryPanel.vue";
import SettingsPanel from "../components/SettingsPanel.vue";
import OnboardingWizard from "../components/OnboardingWizard.vue";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import { activeProfile, config, persistConfig, refreshConfig } from "../lib/store";
import { applyTheme } from "../lib/theme";
import type { AppConfig, AppInfo } from "../lib/types";
import type { UnlistenFn } from "@tauri-apps/api/event";

type View = "translate" | "history" | "settings";

const view = ref<View>("translate");
const focusTick = ref(0);
const userMenuOpen = ref(false);
const showWizard = ref(false);
const aboutVisible = ref(false);
const appInfo = ref<AppInfo | null>(null);
const unlisteners: UnlistenFn[] = [];

const currentProfile = computed(() => activeProfile(config.value));
const modelTitle = computed(() =>
  currentProfile.value
    ? `${currentProfile.value.name || "未命名"} · ${currentProfile.value.model || "未填写模型"}`
    : "前往设置添加供应商"
);

function goSettings() {
  view.value = "settings";
  userMenuOpen.value = false;
}

async function openAbout() {
  try {
    appInfo.value = await api.getAppInfo();
  } catch {
    appInfo.value = null;
  }
  aboutVisible.value = true;
}

onMounted(async () => {
  await refreshConfig();
  applyTheme(config.value?.ui.theme ?? "light");

  // 首次启动引导：未完成引导且没有可用供应商时弹出向导；已有可用供应商的老配置静默标记完成
  const cfg = config.value;
  if (cfg && !cfg.ui.onboarded) {
    const usable = cfg.profiles.some(
      (p) => (p.protocol === "ollama" || p.api_key.trim()) && p.model.trim()
    );
    if (usable) {
      const next = JSON.parse(JSON.stringify(cfg)) as AppConfig;
      next.ui.onboarded = true;
      try {
        await persistConfig(next);
      } catch {
        /* 忽略 */
      }
    } else {
      showWizard.value = true;
    }
  }

  unlisteners.push(
    await onEvent<void>(EVT.focusInput, () => {
      view.value = "translate";
      focusTick.value++;
    })
  );
  unlisteners.push(await onEvent<void>(EVT.goSettings, () => goSettings()));
  unlisteners.push(await onEvent<void>(EVT.about, () => void openAbout()));
});

watch(
  () => config.value?.ui.theme,
  (mode) => {
    if (mode) applyTheme(mode);
  }
);

onUnmounted(() => {
  unlisteners.forEach((u) => u());
});

const PAGE_TITLE: Record<Exclude<View, "settings">, string> = {
  translate: "翻译",
  history: "历史记录",
};
</script>

<template>
  <div class="app-shell">
    <!-- 左侧栏（DSH 风格浅灰侧栏） -->
    <aside class="app-side">
      <div class="side-brand">
        <div class="brand-mark">译</div>
        <div class="brand-text">
          <span class="brand-name">LingoSnap</span>
        </div>
      </div>

      <nav class="side-nav">
        <div
          class="side-item"
          :class="{ active: view === 'translate' }"
          @click="view = 'translate'"
        >
          <el-icon><ChatLineSquare /></el-icon>
          <span>翻译</span>
        </div>
        <div
          class="side-item"
          :class="{ active: view === 'history' }"
          @click="view = 'history'"
        >
          <el-icon><Clock /></el-icon>
          <span>历史记录</span>
        </div>
      </nav>

      <div class="side-foot">
        <el-popover
          v-model:visible="userMenuOpen"
          placement="top-start"
          trigger="click"
          :width="188"
          :show-arrow="false"
          :offset="8"
          popper-class="side-menu-popper"
        >
          <template #reference>
            <div class="side-user" :title="modelTitle">
              <span class="side-avatar">译</span>
              <span class="side-user-name">{{ currentProfile?.name || "未配置供应商" }}</span>
            </div>
          </template>
          <div class="side-menu">
            <div class="side-menu-item" @click="goSettings">
              <el-icon><Setting /></el-icon>
              <span>设置</span>
            </div>
          </div>
        </el-popover>
      </div>
    </aside>

    <!-- 右侧工作区 -->
    <main class="app-main">
      <header v-if="view !== 'settings'" class="page-head">
        <h1 class="page-title">{{ PAGE_TITLE[view] }}</h1>
      </header>

      <div class="page-body" :class="{ 'no-scroll': view === 'history' }">
        <TranslatePanel
          v-if="view === 'translate'"
          :focus-tick="focusTick"
          @go-settings="view = 'settings'"
        />
        <HistoryPanel v-else-if="view === 'history'" />
        <SettingsPanel v-else />
      </div>
    </main>

    <OnboardingWizard v-model="showWizard" />

    <el-dialog v-model="aboutVisible" title="关于 LingoSnap" width="480">
      <div class="about-body">
        <div class="about-row">
          <span class="about-label">版本</span>
          <span>{{ appInfo?.version || "-" }}</span>
        </div>
        <div class="about-row">
          <span class="about-label">数据目录</span>
          <span class="mono">{{ appInfo?.exe_dir || "-" }}</span>
        </div>
        <div class="about-row">
          <span class="about-label">运行模式</span>
          <span>便携版：配置、历史与截图均保存在程序同目录</span>
        </div>
        <div class="about-row">
          <span class="about-label">快捷键</span>
          <span>
            输入翻译 {{ config?.hotkeys.input || "-" }} · 划词翻译
            {{ config?.hotkeys.selection || "-" }} · 截图翻译
            {{ config?.hotkeys.screenshot_translate || "-" }} · 截图 OCR
            {{ config?.hotkeys.screenshot_ocr || "-" }}
          </span>
        </div>
      </div>
    </el-dialog>
  </div>
</template>

<style scoped>
.about-body {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.about-row {
  display: flex;
  gap: 12px;
  font-size: 13px;
  line-height: 1.6;
  color: var(--ls-ink);
}

.about-label {
  flex: none;
  width: 64px;
  color: var(--ls-ink-3);
}
</style>
