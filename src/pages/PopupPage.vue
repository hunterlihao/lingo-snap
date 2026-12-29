<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { ElMessage } from "element-plus";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import { newRequestId } from "../lib/store";
import { applyTheme } from "../lib/theme";
import { LANG_OPTIONS } from "../lib/types";
import type {
  ChunkPayload,
  DonePayload,
  ErrorPayload,
  PopupInit,
  Profile,
} from "../lib/types";
import type { UnlistenFn } from "@tauri-apps/api/event";

const init = ref<PopupInit | null>(null);
const resultText = ref("");
const errorMsg = ref("");
const status = ref<"idle" | "translating" | "done" | "error">("idle");
const pinned = ref(false);
const showSource = ref(true);
const copied = ref<"result" | "source" | "">("");
const contentRef = ref<HTMLElement | null>(null);
const fontScale = ref(1);
// OCR 弹窗是否已点击“翻译”
const translated = ref(false);
// 目标语言 / 供应商切换
const targetLang = ref("");
const profileId = ref("");
const profiles = ref<Profile[]>([]);
const speakingKey = ref<"result" | "source" | "">("");
// profile_id -> 显示名称
const profileNames = ref<Record<string, string>>({});
const activeName = ref("");
// 是否开启中英双向翻译（目标语言选“自动”时由后端按原文语言决定）
const bidirectional = ref(false);
// 术语表添加状态
const glossaryAdded = ref(false);
let glossaryTimer: number | null = null;

let currentRid = "";
let copiedTimer: number | null = null;
const unlisteners: UnlistenFn[] = [];
let resizeObserver: ResizeObserver | null = null;
let resizeTimer: number | null = null;
let lastSentHeight = 0;
let lastResizeAt = 0;

const isOcr = computed(() => init.value?.mode === "ocr");
const ocrUntranslated = computed(() => isOcr.value && !translated.value);

const modeLabel = computed(() => {
  const m = init.value?.mode ?? "";
  if (m === "selection") return "划词翻译";
  if (m === "screenshot") return "截图翻译";
  if (m === "ocr") return "截图 OCR";
  if (m === "clipboard") return "剪贴板翻译";
  if (m === "error") return "提示";
  return "翻译";
});

const langChoices = computed(() =>
  bidirectional.value ? [{ value: "auto", label: "自动（双向）" }, ...LANG_OPTIONS] : LANG_OPTIONS
);

// 仅在译文完成、原文为较短单行时允许一键加入术语表
const canAddGlossary = computed(() => {
  if (status.value !== "done" || ocrUntranslated.value) return false;
  const src = sourceText.value.trim();
  const dst = resultText.value.trim();
  return (
    src.length > 0 &&
    src.length <= 80 &&
    !src.includes("\n") &&
    dst.length > 0 &&
    dst.length <= 120
  );
});

const providerLabel = computed(() => {
  const i = init.value;
  if (!i) return "";
  if (i.use_vision && !translated.value) return "视觉模型";
  if (profileId.value && profileNames.value[profileId.value]) {
    return profileNames.value[profileId.value];
  }
  if (i.profile_id && profileNames.value[i.profile_id]) return profileNames.value[i.profile_id];
  return activeName.value;
});

const sourceText = computed(() => init.value?.text || init.value?.ocr_text || "");
const hasSource = computed(() => !!sourceText.value);
const resultLabel = computed(() => (ocrUntranslated.value ? "识别结果" : "译文"));
const canRetry = computed(() => {
  const i = init.value;
  if (!i || i.mode === "error") return false;
  if (i.mode === "ocr") return translated.value;
  return true;
});
const showCtx = computed(() => {
  const i = init.value;
  if (!i || i.mode === "error") return false;
  if (i.mode === "ocr" && !translated.value) return false;
  return true;
});
const showCaret = computed(() => status.value === "translating" && !!resultText.value);

function scheduleResize(force = false) {
  // 已排队时不再重置计时，避免流式输出期间计时器被持续推迟而永远不调整
  if (resizeTimer !== null) {
    if (!force) return;
    window.clearTimeout(resizeTimer);
    resizeTimer = null;
  }
  const translating = status.value === "translating";
  // 流式输出时限制窗口伸缩频率，减少 WebView 反复重绘造成的闪动；其余场景下一帧即适配
  const minGap = translating ? 120 : 16;
  const wait = Math.max(16, minGap - (performance.now() - lastResizeAt));
  resizeTimer = window.setTimeout(() => {
    resizeTimer = null;
    const h = contentRef.value?.scrollHeight ?? 0;
    if (h <= 0) return;
    // 预留窗口边框与取整误差，避免内容恰好铺满时出现多余滚动条
    const target = Math.ceil(h) + 8;
    if (target === lastSentHeight) return;
    // 流式阶段只放大不缩小，避免内容行数波动导致窗口来回抖动
    if (status.value === "translating" && target < lastSentHeight) return;
    lastSentHeight = target;
    lastResizeAt = performance.now();
    api.resizePopup(target).catch(() => {});
  }, wait);
}

function markCopied(target: "result" | "source") {
  copied.value = target;
  if (copiedTimer !== null) window.clearTimeout(copiedTimer);
  copiedTimer = window.setTimeout(() => {
    copied.value = "";
  }, 1400);
}

async function stop() {
  if (currentRid) {
    try {
      await api.cancelTranslate(currentRid);
    } catch {
      /* 忽略 */
    }
  }
  if (status.value === "translating") status.value = "idle";
}

async function start() {
  const i = init.value;
  if (!i || i.mode === "error") return;
  if (i.mode === "ocr" && !translated.value) return;
  if (status.value === "translating") await stop();
  resultText.value = "";
  errorMsg.value = "";
  speakingKey.value = "";
  status.value = "translating";
  const rid = newRequestId();
  currentRid = rid;
  const pid = profileId.value || i.profile_id || undefined;
  const tl = targetLang.value && targetLang.value !== "auto" ? targetLang.value : undefined;
  try {
    if (i.use_vision && i.crop_id && !translated.value) {
      await api.translateImage({
        request_id: rid,
        crop_id: i.crop_id,
        profile_id: pid,
        target_lang: tl,
        mode: i.mode,
      });
    } else {
      const isShot = i.mode === "screenshot" || i.mode === "ocr" || i.mode === "clipboard";
      const histMode = i.mode === "ocr" ? "screenshot" : i.mode;
      await api.translateText({
        request_id: rid,
        text: sourceText.value,
        profile_id: pid,
        target_lang: tl,
        mode: histMode,
        crop_id: isShot ? i.crop_id || undefined : undefined,
      });
    }
  } catch (e) {
    status.value = "error";
    errorMsg.value = String(e);
  }
}

function translateOcr() {
  if (!isOcr.value || translated.value) return;
  translated.value = true;
  void start();
}

function retranslate() {
  const i = init.value;
  if (!i || i.mode === "error") return;
  if (i.mode === "ocr" && !translated.value) return;
  void start();
}

function applyInit(i: PopupInit) {
  void stop();
  // 新内容允许窗口收缩到合适高度
  lastSentHeight = 0;
  lastResizeAt = 0;
  scheduleResize(true);
  init.value = i;
  resultText.value = "";
  errorMsg.value = "";
  copied.value = "";
  pinned.value = false;
  showSource.value = true;
  translated.value = false;
  speakingKey.value = "";
  glossaryAdded.value = false;
  if (i.profile_id) profileId.value = i.profile_id;
  if (i.mode === "error") {
    status.value = "error";
    errorMsg.value = i.error || "未知错误";
    return;
  }
  if (i.mode === "ocr") {
    status.value = "done";
    resultText.value = i.text || i.ocr_text || "";
    return;
  }
  void start();
}

async function copyResult() {
  if (!resultText.value) return;
  try {
    await api.copyText(resultText.value);
    markCopied("result");
  } catch (e) {
    errorMsg.value = String(e);
  }
}

async function copySource() {
  if (!sourceText.value) return;
  try {
    await api.copyText(sourceText.value);
    markCopied("source");
  } catch (e) {
    errorMsg.value = String(e);
  }
}

async function addToGlossary() {
  if (!canAddGlossary.value) return;
  try {
    await api.addGlossary(sourceText.value.trim(), resultText.value.trim());
    glossaryAdded.value = true;
    if (glossaryTimer !== null) window.clearTimeout(glossaryTimer);
    glossaryTimer = window.setTimeout(() => {
      glossaryAdded.value = false;
    }, 2000);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function toggleSpeak(key: "result" | "source", text: string) {
  if (!text.trim()) return;
  try {
    if (speakingKey.value === key) {
      await api.stopSpeak();
      speakingKey.value = "";
    } else {
      await api.speak(text);
      speakingKey.value = key;
    }
  } catch (e) {
    errorMsg.value = String(e);
  }
}

function close() {
  void stop();
  void api.stopSpeak().catch(() => {});
  void api.hidePopup();
}

async function togglePin() {
  pinned.value = !pinned.value;
  try {
    await api.setPopupPinned(pinned.value);
  } catch {
    /* 忽略 */
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    close();
    return;
  }
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === "c") {
    const sel = window.getSelection()?.toString() ?? "";
    if (!sel && resultText.value && status.value !== "translating") {
      e.preventDefault();
      void copyResult();
    }
    return;
  }
  if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === "p") {
    e.preventDefault();
    void togglePin();
  }
}

onMounted(async () => {
  unlisteners.push(await onEvent<PopupInit>(EVT.popupInit, (p) => applyInit(p)));
  unlisteners.push(
    await onEvent<ChunkPayload>(EVT.chunk, (p) => {
      if (p.request_id !== currentRid) return;
      resultText.value += p.delta;
    })
  );
  unlisteners.push(
    await onEvent<DonePayload>(EVT.done, (p) => {
      if (p.request_id !== currentRid) return;
      resultText.value = p.text;
      status.value = "done";
      // 翻译结束后按最终内容高度精确适配一次
      scheduleResize(true);
    })
  );
  unlisteners.push(
    await onEvent<ErrorPayload>(EVT.error, (p) => {
      if (p.request_id !== currentRid) return;
      errorMsg.value = p.message;
      status.value = "error";
      scheduleResize(true);
    })
  );
  window.addEventListener("keydown", onKeydown);

  if (contentRef.value) {
    resizeObserver = new ResizeObserver(() => scheduleResize());
    resizeObserver.observe(contentRef.value);
  }

  // 读取供应商名称、主题与默认目标语言
  api
    .getConfig()
    .then((cfg) => {
      const map: Record<string, string> = {};
      cfg.profiles.forEach((p) => (map[p.id] = p.name));
      profileNames.value = map;
      profiles.value = cfg.profiles;
      activeName.value = cfg.profiles.find((p) => p.id === cfg.active_profile_id)?.name ?? "";
      if (!profileId.value) profileId.value = cfg.active_profile_id;
      bidirectional.value = !!cfg.translate.bidirectional;
      if (!targetLang.value) {
        targetLang.value = bidirectional.value ? "auto" : cfg.translate.target_lang;
      }
      applyTheme(cfg.ui.theme);
      fontScale.value = cfg.ui.popup_font_scale || 1;
    })
    .catch(() => {});

  try {
    const current = await api.getPopupInit();
    if (current) applyInit(current);
  } catch {
    /* 忽略 */
  }
});

onUnmounted(() => {
  unlisteners.forEach((u) => u());
  window.removeEventListener("keydown", onKeydown);
  resizeObserver?.disconnect();
  if (resizeTimer !== null) window.clearTimeout(resizeTimer);
  if (copiedTimer !== null) window.clearTimeout(copiedTimer);
  if (glossaryTimer !== null) window.clearTimeout(glossaryTimer);
  void stop();
});
</script>

<template>
  <div class="popup-root" :style="{ '--popup-scale': fontScale }">
    <div ref="contentRef" class="popup-content">
      <!-- 标题栏（可拖动） -->
      <header class="popup-header" data-tauri-drag-region>
        <div class="popup-brand" data-tauri-drag-region>
          <span class="popup-dot"></span>
          <span class="popup-mode" data-tauri-drag-region>{{ modeLabel }}</span>
          <span v-if="providerLabel" class="popup-provider" data-tauri-drag-region>{{ providerLabel }}</span>
        </div>
        <div class="popup-header-actions">
          <button class="icon-btn" :class="{ on: pinned }" @click="togglePin">
            {{ pinned ? "已固定" : "固定" }}
          </button>
          <button class="icon-btn" @click="close">关闭</button>
        </div>
      </header>

      <div class="popup-body">
        <!-- 原文区 -->
        <section v-if="hasSource" class="popup-block">
          <div class="popup-block-head">
            <span class="popup-label">{{ init?.mode === "ocr" ? "识别原文" : "原文" }}</span>
            <div class="popup-block-actions">
              <button v-if="sourceText" class="text-btn" @click="toggleSpeak('source', sourceText)">
                {{ speakingKey === "source" ? "停止" : "朗读" }}
              </button>
              <button v-if="sourceText" class="text-btn" @click="showSource = !showSource">
                {{ showSource ? "收起" : "展开" }}
              </button>
              <button v-if="sourceText" class="text-btn" @click="copySource">
                {{ copied === "source" ? "已复制" : "复制" }}
              </button>
            </div>
          </div>
          <div v-if="showSource" class="popup-source">
            {{ sourceText }}
          </div>
        </section>

        <!-- 译文区 -->
        <section class="popup-block">
          <div class="popup-block-head">
            <span class="popup-label">{{ resultLabel }}</span>
            <div class="popup-block-actions">
              <span v-if="status === 'translating'" class="popup-status">
                <i class="pulse-dot"></i>翻译中
              </span>
              <span v-else-if="status === 'done' && resultText" class="popup-status">完成</span>
              <button
                v-if="canAddGlossary"
                class="text-btn"
                :disabled="glossaryAdded"
                @click="addToGlossary"
              >
                {{ glossaryAdded ? "已加入术语表" : "加入术语表" }}
              </button>
              <button
                v-if="resultText && status !== 'translating'"
                class="text-btn"
                @click="toggleSpeak('result', resultText)"
              >
                {{ speakingKey === "result" ? "停止" : "朗读" }}
              </button>
            </div>
          </div>
          <div class="popup-result">
            <template v-if="errorMsg">
              <div class="error-text">{{ errorMsg }}</div>
            </template>
            <template v-else-if="resultText">
              <span>{{ resultText }}</span>
              <span v-if="showCaret" class="stream-caret"></span>
            </template>
            <span v-else-if="status === 'translating'" class="stream-caret"></span>
          </div>
        </section>

        <!-- 操作区：左侧语言/供应商切换，右侧操作按钮 -->
        <footer class="popup-actions">
          <div v-if="showCtx" class="popup-ctx">
            <el-select v-model="targetLang" size="small" class="popup-select" @change="retranslate">
              <el-option v-for="l in langChoices" :key="l.value" :label="l.label" :value="l.value" />
            </el-select>
            <el-select
              v-if="profiles.length > 1"
              v-model="profileId"
              size="small"
              class="popup-select"
              @change="retranslate"
            >
              <el-option v-for="p in profiles" :key="p.id" :label="p.name" :value="p.id" />
            </el-select>
          </div>
          <div class="popup-action-btns">
            <button class="btn-primary" :disabled="!resultText" @click="copyResult">
              {{
                ocrUntranslated
                  ? copied === "result"
                    ? "已复制结果"
                    : "复制结果"
                  : copied === "result"
                    ? "已复制译文"
                    : "复制译文"
              }}
            </button>
            <button v-if="ocrUntranslated && sourceText" class="btn-ghost" @click="translateOcr">
              翻译
            </button>
            <button v-if="canRetry" class="btn-ghost" :disabled="status === 'translating'" @click="start">
              重新翻译
            </button>
            <button v-if="status === 'translating'" class="btn-ghost" @click="stop">停止</button>
          </div>
        </footer>
      </div>
    </div>
  </div>
</template>
