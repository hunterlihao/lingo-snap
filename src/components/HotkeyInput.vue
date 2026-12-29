<script setup lang="ts">
import { onUnmounted, ref } from "vue";

const props = defineProps<{ modelValue: string }>();
const emit = defineEmits<{ (e: "update:modelValue", v: string): void }>();

const recording = ref(false);

function buildAccel(e: KeyboardEvent): string | null {
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");

  const key = e.key;
  if (["Control", "Alt", "Shift", "Meta"].includes(key)) return null;

  let main = "";
  if (key.length === 1) {
    const up = key.toUpperCase();
    if (/[A-Z0-9]/.test(up)) main = up;
    else if (key === " ") main = "Space";
    else main = key;
  } else if (/^F\d{1,2}$/.test(key)) {
    main = key;
  } else {
    const map: Record<string, string> = {
      ArrowUp: "Up",
      ArrowDown: "Down",
      ArrowLeft: "Left",
      ArrowRight: "Right",
      Enter: "Return",
      Tab: "Tab",
      Backspace: "Backspace",
      Delete: "Delete",
      Home: "Home",
      End: "End",
      PageUp: "PageUp",
      PageDown: "PageDown",
      Escape: "Esc",
    };
    main = map[key] ?? "";
  }
  if (!main) return null;
  // 非功能键必须带修饰键，避免单键全局热键误触
  if (mods.length === 0 && !/^F\d{1,2}$/.test(main)) return null;
  return [...mods, main].join("+");
}

function onKeydown(e: KeyboardEvent) {
  if (!recording.value) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.key === "Escape") {
    stopRecording();
    return;
  }
  const accel = buildAccel(e);
  if (accel) {
    emit("update:modelValue", accel);
    stopRecording();
  }
}

function startRecording() {
  if (recording.value) return;
  recording.value = true;
  window.addEventListener("keydown", onKeydown, true);
}

function stopRecording() {
  recording.value = false;
  window.removeEventListener("keydown", onKeydown, true);
}

function clear() {
  emit("update:modelValue", "");
}

onUnmounted(() => stopRecording());
</script>

<template>
  <div class="hk-input">
    <el-input
      :model-value="recording ? '请按下组合键…' : props.modelValue"
      readonly
      size="small"
      placeholder="点击后按下组合键（如 Alt+D）"
      :class="{ recording }"
      @click="startRecording"
      @blur="stopRecording"
    />
    <el-button size="small" text :disabled="!props.modelValue" @click="clear">清除</el-button>
  </div>
</template>

<style scoped>
.hk-input {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
}

.recording :deep(.el-input__wrapper) {
  box-shadow: 0 0 0 1px var(--el-color-primary) inset;
}
</style>
