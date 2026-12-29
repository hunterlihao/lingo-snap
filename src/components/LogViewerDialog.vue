<script setup lang="ts">
import { ref, watch } from "vue";
import { ElMessage } from "element-plus";
import * as api from "../lib/api";

const props = defineProps<{ modelValue: boolean }>();
const emit = defineEmits<{ (e: "update:modelValue", v: boolean): void }>();

const logs = ref("");
const loading = ref(false);
const exporting = ref(false);

async function load() {
  loading.value = true;
  try {
    logs.value = await api.readLogs(400);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

watch(
  () => props.modelValue,
  (v) => {
    if (v) void load();
  }
);

async function copyAll() {
  if (!logs.value) return;
  try {
    await api.copyText(logs.value);
    ElMessage.success("已复制全部日志");
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function exportDiag() {
  exporting.value = true;
  try {
    const path = await api.exportDiagnostics();
    if (!path) return; // 用户取消
    ElMessage.success({ message: `诊断信息已导出：${path}`, duration: 4000 });
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    exporting.value = false;
  }
}
</script>

<template>
  <el-dialog
    :model-value="props.modelValue"
    title="运行日志"
    width="720"
    @update:model-value="(v: boolean) => emit('update:modelValue', v)"
  >
    <div class="log-viewer">
      <div class="log-toolbar">
        <span class="log-tip">显示最近 400 行（logs/app.log）</span>
        <div class="row-gap">
          <el-button size="small" :loading="loading" @click="load">刷新</el-button>
          <el-button size="small" :disabled="!logs" @click="copyAll">复制全部</el-button>
          <el-button size="small" :loading="exporting" @click="exportDiag">导出诊断</el-button>
        </div>
      </div>
      <pre class="log-pre">{{ logs || "暂无日志" }}</pre>
    </div>
  </el-dialog>
</template>

<style scoped>
.log-viewer {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.log-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.log-tip {
  font-size: 12px;
  color: var(--ls-ink-3);
}

.log-pre {
  margin: 0;
  height: 420px;
  overflow: auto;
  padding: 10px 12px;
  border: 1px solid var(--ls-border-light);
  border-radius: var(--ls-r-sm);
  background: var(--ls-code-bg);
  color: var(--ls-ink-2);
  font-family: var(--ls-font-code);
  font-size: 12px;
  line-height: 1.6;
  white-space: pre-wrap;
  word-break: break-all;
}
</style>
