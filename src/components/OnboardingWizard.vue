<script setup lang="ts">
import { computed, ref } from "vue";
import { ElMessage } from "element-plus";
import * as api from "../lib/api";
import { persistConfig, refreshConfig } from "../lib/store";
import { PROTOCOL_OPTIONS } from "../lib/types";
import type { AppConfig, Profile, Protocol } from "../lib/types";

const props = defineProps<{ modelValue: boolean }>();
const emit = defineEmits<{
  (e: "update:modelValue", v: boolean): void;
  (e: "done"): void;
}>();

interface Template {
  key: string;
  label: string;
  desc: string;
  name: string;
  protocol: Protocol;
  base_url: string;
  model: string;
}

const TEMPLATES: Template[] = [
  {
    key: "deepseek",
    label: "DeepSeek",
    desc: "国内直连，性价比高",
    name: "DeepSeek",
    protocol: "openai",
    base_url: "https://api.deepseek.com/v1",
    model: "deepseek-chat",
  },
  {
    key: "openai",
    label: "OpenAI",
    desc: "官方接口",
    name: "OpenAI",
    protocol: "openai",
    base_url: "https://api.openai.com/v1",
    model: "gpt-4o-mini",
  },
  {
    key: "anthropic",
    label: "Anthropic",
    desc: "Claude 系列模型",
    name: "Anthropic",
    protocol: "anthropic",
    base_url: "https://api.anthropic.com",
    model: "claude-3-5-haiku-latest",
  },
  {
    key: "ollama",
    label: "Ollama 本地",
    desc: "无需密钥，本地运行",
    name: "Ollama",
    protocol: "ollama",
    base_url: "http://127.0.0.1:11434",
    model: "qwen2.5:7b",
  },
  {
    key: "custom",
    label: "自定义",
    desc: "任意 OpenAI 兼容接口",
    name: "自定义",
    protocol: "openai",
    base_url: "",
    model: "",
  },
];

const step = ref(0);
const picked = ref("");
const profile = ref<Profile>(newProfile());
const models = ref<string[]>([]);
const loadingModels = ref(false);
const testing = ref(false);
const saving = ref(false);

function newProfile(): Profile {
  return {
    id: `p-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`,
    name: "",
    protocol: "openai",
    base_url: "",
    api_key: "",
    model: "",
    temperature: 0.3,
    max_tokens: 335872,
    vision: false,
    vision_model: "",
    input_price: 0,
    output_price: 0,
  };
}

const placeholder = computed(
  () => PROTOCOL_OPTIONS.find((p) => p.value === profile.value.protocol)?.placeholder ?? ""
);
const needsKey = computed(() => profile.value.protocol !== "ollama");
const canFinish = computed(
  () =>
    profile.value.model.trim() !== "" &&
    profile.value.base_url.trim() !== "" &&
    (!needsKey.value || profile.value.api_key.trim() !== "")
);

function pickTemplate(t: Template) {
  picked.value = t.key;
  const id = profile.value.id;
  profile.value = {
    ...newProfile(),
    id,
    name: t.name,
    protocol: t.protocol,
    base_url: t.base_url,
    model: t.model,
  };
  models.value = [];
}

function next() {
  if (!picked.value) {
    ElMessage.warning("请先选择一个模板");
    return;
  }
  step.value = 1;
}

function back() {
  step.value = 0;
}

async function onModelVisible(visible: boolean) {
  if (visible && models.value.length === 0 && !loadingModels.value) {
    await fetchModels();
  }
}

async function fetchModels() {
  loadingModels.value = true;
  try {
    const list = await api.listModels(profile.value);
    models.value = list;
  } catch {
    models.value = [];
  } finally {
    loadingModels.value = false;
  }
}

async function testConn() {
  testing.value = true;
  try {
    const ms = await api.testProfile(profile.value);
    ElMessage.success(`连接成功，耗时 ${ms} ms`);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    testing.value = false;
  }
}

async function finish() {
  if (!canFinish.value) {
    ElMessage.warning("请填写完整的接口信息");
    return;
  }
  saving.value = true;
  try {
    const cfg = await refreshConfig();
    const next = JSON.parse(JSON.stringify(cfg)) as AppConfig;
    next.profiles = [JSON.parse(JSON.stringify(profile.value))];
    next.active_profile_id = profile.value.id;
    next.ui.onboarded = true;
    await persistConfig(next);
    await refreshConfig();
    step.value = 2;
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

async function skip() {
  saving.value = true;
  try {
    const cfg = await refreshConfig();
    const next = JSON.parse(JSON.stringify(cfg)) as AppConfig;
    next.ui.onboarded = true;
    await persistConfig(next);
    await refreshConfig();
    emit("update:modelValue", false);
    emit("done");
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}

function closeDone() {
  emit("update:modelValue", false);
  emit("done");
}
</script>

<template>
  <el-dialog
    :model-value="props.modelValue"
    width="560"
    :close-on-click-modal="false"
    :show-close="false"
    class="wizard-dialog"
  >
    <template #header>
      <div class="wizard-head">
        <span class="wizard-title">欢迎使用 LingoSnap</span>
        <span class="wizard-sub">先配置一个 AI 供应商即可开始翻译</span>
      </div>
    </template>

    <el-steps :active="step" align-center finish-status="success" class="wizard-steps">
      <el-step title="选择模板" />
      <el-step title="配置接口" />
      <el-step title="完成" />
    </el-steps>

    <!-- 步骤 1：模板 -->
    <div v-if="step === 0" class="wizard-body">
      <div class="wizard-grid">
        <button
          v-for="t in TEMPLATES"
          :key="t.key"
          type="button"
          class="wizard-card"
          :class="{ active: picked === t.key }"
          @click="pickTemplate(t)"
        >
          <span class="wizard-card-name">{{ t.label }}</span>
          <span class="wizard-card-desc">{{ t.desc }}</span>
        </button>
      </div>
      <div class="wizard-foot">
        <div class="row-gap">
          <button class="text-btn" :disabled="saving" @click="skip">跳过</button>
          <el-button type="primary" @click="next">下一步</el-button>
        </div>
      </div>
    </div>

    <!-- 步骤 2：配置 -->
    <div v-else-if="step === 1" class="wizard-body">
      <div class="wizard-form">
        <div class="set-row">
          <div class="set-row-main">
            <div class="set-row-title">名称</div>
          </div>
          <div class="set-row-ctrl">
            <el-input v-model="profile.name" size="small" placeholder="如 DeepSeek" style="width: 280px" />
          </div>
        </div>
        <div class="set-row">
          <div class="set-row-main">
            <div class="set-row-title">协议</div>
          </div>
          <div class="set-row-ctrl">
            <el-select v-model="profile.protocol" size="small" style="width: 280px">
              <el-option v-for="p in PROTOCOL_OPTIONS" :key="p.value" :label="p.label" :value="p.value" />
            </el-select>
          </div>
        </div>
        <div class="set-row">
          <div class="set-row-main">
            <div class="set-row-title">BaseURL</div>
          </div>
          <div class="set-row-ctrl">
            <el-input v-model="profile.base_url" size="small" :placeholder="placeholder" style="width: 280px" />
          </div>
        </div>
        <div v-if="needsKey" class="set-row">
          <div class="set-row-main">
            <div class="set-row-title">API Key</div>
          </div>
          <div class="set-row-ctrl">
            <el-input
              v-model="profile.api_key"
              size="small"
              type="password"
              show-password
              placeholder="填写接口密钥"
              style="width: 280px"
            />
          </div>
        </div>
        <div class="set-row">
          <div class="set-row-main">
            <div class="set-row-title">模型</div>
          </div>
          <div class="set-row-ctrl">
            <el-select
              v-model="profile.model"
              size="small"
              filterable
              allow-create
              default-first-option
              :loading="loadingModels"
              placeholder="选择或输入模型名"
              style="width: 280px"
              @visible-change="onModelVisible"
            >
              <el-option v-for="m in models" :key="m" :label="m" :value="m" />
            </el-select>
          </div>
        </div>
      </div>
      <div class="wizard-foot">
        <div class="row-gap">
          <button class="text-btn" :disabled="saving" @click="skip">跳过</button>
          <el-button size="small" :loading="testing" @click="testConn">测试连接</el-button>
          <el-button size="small" @click="back">上一步</el-button>
          <el-button size="small" type="primary" :loading="saving" :disabled="!canFinish" @click="finish">
            完成
          </el-button>
        </div>
      </div>
    </div>

    <!-- 步骤 3：完成 -->
    <div v-else class="wizard-body">
      <div class="wizard-done">
        <div class="wizard-done-mark">✓</div>
        <div class="wizard-done-title">配置完成</div>
        <div class="wizard-done-desc">已启用「{{ profile.name || "自定义" }} · {{ profile.model }}」</div>
      </div>
      <div class="wizard-foot">
        <el-button type="primary" @click="closeDone">开始使用</el-button>
      </div>
    </div>
  </el-dialog>
</template>

<style scoped>
.wizard-head {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.wizard-title {
  font-size: 16px;
  font-weight: 600;
  color: var(--ls-ink);
}

.wizard-sub {
  font-size: 12px;
  color: var(--ls-ink-3);
}

.wizard-steps {
  margin: 4px 0 18px;
}

.wizard-body {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.wizard-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.wizard-card {
  appearance: none;
  text-align: left;
  border: 1px solid var(--ls-border);
  background: var(--ls-bg);
  border-radius: var(--ls-r-sm);
  padding: 12px 14px;
  cursor: pointer;
  display: flex;
  flex-direction: column;
  gap: 4px;
  transition: border-color 0.15s var(--ls-ease), background-color 0.15s var(--ls-ease);
}

.wizard-card:hover {
  border-color: var(--ls-hover-border);
  background: var(--ls-bg-hover-solid);
}

.wizard-card.active {
  border-color: var(--ls-blue);
  background: var(--ls-bg-blue-soft);
}

.wizard-card-name {
  font-size: 13px;
  color: var(--ls-ink);
}

.wizard-card-desc {
  font-size: 12px;
  color: var(--ls-ink-3);
}

.wizard-form {
  border: 1px solid var(--ls-border-light);
  border-radius: var(--ls-r-sm);
  padding: 4px 12px;
  background: var(--ls-bg);
}

.wizard-foot {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding-top: 4px;
}

.wizard-done {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  padding: 18px 0 8px;
}

.wizard-done-mark {
  width: 40px;
  height: 40px;
  border-radius: 50%;
  background: var(--ls-green-soft);
  color: var(--ls-green-ink);
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 18px;
}

.wizard-done-title {
  font-size: 14px;
  color: var(--ls-ink);
}

.wizard-done-desc {
  font-size: 12px;
  color: var(--ls-ink-3);
}
</style>
