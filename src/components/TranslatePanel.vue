<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { ElMessage } from "element-plus";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import { activeProfile, config, newRequestId, refreshConfig } from "../lib/store";
import { LANG_OPTIONS } from "../lib/types";
import type { ChunkPayload, DonePayload, ErrorPayload } from "../lib/types";
import type { UnlistenFn } from "@tauri-apps/api/event";

const props = defineProps<{ focusTick: number }>();
const emit = defineEmits<{ (e: "go-settings"): void }>();

const inputText = ref("");
const resultText = ref("");
const translating = ref(false);
const errorMsg = ref("");
const targetLang = ref("zh-CN");
const inputRef = ref<HTMLTextAreaElement | null>(null);
const speakingKey = ref<"result" | "source" | "">("");
let currentRid = "";
const unlisteners: UnlistenFn[] = [];

const profiles = computed(() => config.value?.profiles ?? []);
const currentProfile = computed(() => activeProfile(config.value));
const inputLen = computed(() => inputText.value.trim().length);
const resultLen = computed(() => resultText.value.length);

function focusInput() {
  nextTick(() => inputRef.value?.focus());
}

onMounted(async () => {
  await refreshConfig();
  targetLang.value = config.value?.translate.target_lang ?? "zh-CN";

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
      translating.value = false;
    })
  );
  unlisteners.push(
    await onEvent<ErrorPayload>(EVT.error, (p) => {
      if (p.request_id !== currentRid) return;
      errorMsg.value = p.message;
      translating.value = false;
    })
  );
  if (props.focusTick > 0) focusInput();
});

watch(
  () => props.focusTick,
  () => focusInput()
);

onUnmounted(() => {
  unlisteners.forEach((u) => u());
  if (currentRid && translating.value) {
    api.cancelTranslate(currentRid).catch(() => {});
  }
  if (speakingKey.value) {
    api.stopSpeak().catch(() => {});
  }
});

watch(resultText, () => {
  if (speakingKey.value === "result") speakingKey.value = "";
});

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
    ElMessage.error(String(e));
  }
}

// 切换供应商时立刻保存 active_profile_id
async function onProfileChange(id: string) {
  if (!config.value) return;
  const next = JSON.parse(JSON.stringify(config.value));
  next.active_profile_id = id;
  try {
    await api.saveConfig(next);
    await refreshConfig();
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function doTranslate() {
  const text = inputText.value.trim();
  if (!text) {
    ElMessage.warning("请输入要翻译的文本");
    return;
  }
  if (!config.value) return;
  if (!currentProfile.value) {
    emit("go-settings");
    return;
  }
  if (translating.value && currentRid) {
    await stop();
  }
  resultText.value = "";
  errorMsg.value = "";
  translating.value = true;
  currentRid = newRequestId();
  try {
    await api.translateText({
      request_id: currentRid,
      text,
      target_lang: targetLang.value,
      mode: "text",
    });
  } catch (e) {
    translating.value = false;
    errorMsg.value = String(e);
  }
}

async function stop() {
  if (currentRid) {
    try {
      await api.cancelTranslate(currentRid);
    } catch {
      /* 忽略 */
    }
  }
  translating.value = false;
}

async function copyResult() {
  if (!resultText.value) return;
  try {
    await api.copyText(resultText.value);
    ElMessage.success("已复制译文");
  } catch (e) {
    ElMessage.error(String(e));
  }
}

function clearAll() {
  if (translating.value) stop();
  if (speakingKey.value) {
    api.stopSpeak().catch(() => {});
    speakingKey.value = "";
  }
  inputText.value = "";
  resultText.value = "";
  errorMsg.value = "";
}

function swapText() {
  if (!resultText.value) return;
  const oldInput = inputText.value;
  inputText.value = resultText.value;
  resultText.value = oldInput;
}
</script>

<template>
  <div class="translate-page">
    <!-- 未配置供应商提示 -->
    <div v-if="!currentProfile" class="tr-notice">
      <span>还没有可用的 AI 供应商</span>
      <el-button size="small" type="primary" @click="emit('go-settings')">前往设置</el-button>
    </div>

    <!-- 双语对开稿纸 -->
    <div class="sheet">
      <div class="sheet-top">
        <div class="sheet-ctx">
          <span class="ctx-dot"></span>
          <el-select
            v-if="profiles.length"
            :model-value="currentProfile?.id"
            class="ghost-select provider-select"
            placeholder="选择供应商"
            @update:model-value="onProfileChange"
          >
            <el-option v-for="p in profiles" :key="p.id" :label="p.name" :value="p.id" />
          </el-select>
          <span v-else class="muted">未配置供应商</span>

          <span class="ctx-arrow">/</span>
          <el-select v-model="targetLang" class="ghost-select target-select">
            <el-option v-for="l in LANG_OPTIONS" :key="l.value" :label="l.label" :value="l.value" />
          </el-select>
        </div>

        <div class="sheet-meta">
          <span v-if="translating" class="sheet-status"><i class="pulse-dot"></i>翻译中</span>
          <span v-else-if="resultText" class="sheet-status">已完成</span>
        </div>
      </div>

      <div class="sheet-body">
        <!-- 原文 -->
        <section class="pane pane-source">
          <div class="pane-head">
            <span class="pane-label">原文</span>
            <div class="pane-tools">
              <span class="pane-count" style="margin-right: 4px">{{ inputLen }} 字</span>
              <button
                class="text-btn"
                :disabled="!inputText.trim()"
                @click="toggleSpeak('source', inputText)"
              >
                {{ speakingKey === "source" ? "停止" : "朗读" }}
              </button>
            </div>
          </div>
          <textarea
            ref="inputRef"
            v-model="inputText"
            class="source-input"
            spellcheck="false"
            placeholder="输入或粘贴文本…"
            @keydown.ctrl.enter.prevent="doTranslate"
            @keydown.meta.enter.prevent="doTranslate"
          ></textarea>
        </section>

        <!-- 译文 -->
        <section class="pane pane-result">
          <div class="pane-head">
            <span class="pane-label">译文</span>
            <div class="pane-tools">
              <span v-if="resultLen" class="pane-count" style="margin-right: 4px">{{ resultLen }} 字</span>
              <button
                class="text-btn"
                :disabled="!resultText || translating"
                @click="toggleSpeak('result', resultText)"
              >
                {{ speakingKey === "result" ? "停止" : "朗读" }}
              </button>
              <button class="text-btn" :disabled="!resultText" @click="copyResult">复制</button>
            </div>
          </div>
          <div class="result-body">
            <template v-if="errorMsg">
              <div class="error-text">{{ errorMsg }}</div>
            </template>
            <template v-else-if="resultText">
              <span>{{ resultText }}</span>
              <span v-if="translating" class="stream-caret"></span>
            </template>
            <span v-else-if="translating" class="stream-caret"></span>
          </div>
        </section>
      </div>

      <div class="sheet-actions">
        <div class="sheet-actions-left">
          <button class="text-btn" :disabled="!resultText" @click="swapText">交换原文</button>
          <button class="text-btn" :disabled="!inputText && !resultText" @click="clearAll">清空</button>
        </div>
        <div class="sheet-actions-right">
          <el-button v-if="translating" @click="stop">停止</el-button>
          <el-button type="primary" class="translate-btn" :loading="translating" @click="doTranslate">
            <span>翻译</span>
            <kbd v-if="!translating" class="btn-kbd">Ctrl ↵</kbd>
          </el-button>
        </div>
      </div>
    </div>
  </div>
</template>
