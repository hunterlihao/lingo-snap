<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { ElMessage } from "element-plus";
import * as api from "../lib/api";
import { PROTOCOL_OPTIONS } from "../lib/types";
import type { Profile } from "../lib/types";

const props = defineProps<{ profile: Profile }>();

const models = ref<string[]>([]);
const loadingModels = ref(false);
const testing = ref(false);
const showKey = ref(false);

const placeholder = computed(
  () => PROTOCOL_OPTIONS.find((p) => p.value === props.profile.protocol)?.placeholder ?? ""
);

watch(
  () => [props.profile.base_url, props.profile.protocol],
  () => {
    models.value = [];
  }
);

function onModelVisible(visible: boolean) {
  if (visible && models.value.length === 0 && !loadingModels.value) {
    void fetchModels();
  }
}

async function fetchModels() {
  loadingModels.value = true;
  try {
    const list = await api.listModels(props.profile);
    models.value = list;
    ElMessage.success(`获取到 ${list.length} 个模型`);
  } catch (e) {
    models.value = [];
    ElMessage.error(String(e));
  } finally {
    loadingModels.value = false;
  }
}

async function testConn() {
  testing.value = true;
  try {
    const ms = await api.testProfile(props.profile);
    ElMessage.success(`连接成功，耗时 ${ms} ms`);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    testing.value = false;
  }
}
</script>

<template>
  <div class="pe">
    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">名称</div>
      </div>
      <div class="set-row-ctrl">
        <el-input
          v-model="props.profile.name"
          size="small"
          placeholder="如 DeepSeek"
          style="width: 280px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">协议</div>
      </div>
      <div class="set-row-ctrl">
        <el-select v-model="props.profile.protocol" size="small" style="width: 280px">
          <el-option v-for="p in PROTOCOL_OPTIONS" :key="p.value" :label="p.label" :value="p.value" />
        </el-select>
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">BaseURL</div>
      </div>
      <div class="set-row-ctrl">
        <el-input
          v-model="props.profile.base_url"
          size="small"
          :placeholder="placeholder"
          style="width: 280px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">API Key</div>
      </div>
      <div class="set-row-ctrl">
        <el-input
          v-model="props.profile.api_key"
          size="small"
          :type="showKey ? 'text' : 'password'"
          placeholder="填写接口密钥"
          style="width: 280px"
        >
          <template #append>
            <el-button size="small" @click="showKey = !showKey">{{ showKey ? "隐藏" : "显示" }}</el-button>
          </template>
        </el-input>
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">模型</div>
      </div>
      <div class="set-row-ctrl">
        <el-select
          v-model="props.profile.model"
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

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">温度</div>
      </div>
      <div class="set-row-ctrl pe-temp">
        <el-slider v-model="props.profile.temperature" :min="0" :max="2" :step="0.1" size="small" />
        <span class="pe-temp-val">{{ props.profile.temperature.toFixed(1) }}</span>
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">Max Tokens</div>
      </div>
      <div class="set-row-ctrl">
        <el-input-number
          v-model="props.profile.max_tokens"
          :min="64"
          :max="1000000"
          :step="1024"
          size="small"
          controls-position="right"
          style="width: 140px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">输入单价（元/百万 tokens）</div>
      </div>
      <div class="set-row-ctrl">
        <el-input-number
          v-model="props.profile.input_price"
          :min="0"
          :max="100000"
          :step="0.1"
          :precision="4"
          size="small"
          controls-position="right"
          style="width: 140px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">输出单价（元/百万 tokens）</div>
      </div>
      <div class="set-row-ctrl">
        <el-input-number
          v-model="props.profile.output_price"
          :min="0"
          :max="100000"
          :step="0.1"
          :precision="4"
          size="small"
          controls-position="right"
          style="width: 140px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">视觉模型</div>
      </div>
      <div class="set-row-ctrl pe-vision-row">
        <el-switch v-model="props.profile.vision" />
        <el-input
          v-if="props.profile.vision"
          v-model="props.profile.vision_model"
          size="small"
          placeholder="视觉模型名，如 gpt-4o / qwen-vl-max"
          style="width: 280px"
        />
      </div>
    </div>

    <div class="set-row">
      <div class="set-row-main">
        <div class="set-row-title">连接测试</div>
      </div>
      <div class="set-row-ctrl">
        <el-button size="small" :loading="testing" @click="testConn">测试连接</el-button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.pe-vision-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.pe-temp {
  width: 280px;
}

.pe-temp :deep(.el-slider) {
  flex: 1;
  height: 24px;
}

.pe-temp :deep(.el-slider__runway) {
  margin: 9px 0;
}

.pe-temp-val {
  width: 26px;
  text-align: right;
  font-size: 12px;
  color: #61666b;
}
</style>
