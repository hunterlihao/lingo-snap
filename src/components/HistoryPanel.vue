<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import { ElMessage, ElMessageBox } from "element-plus";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import { MODE_LABEL, langLabel } from "../lib/types";
import type { HistoryItem } from "../lib/types";
import type { UnlistenFn } from "@tauri-apps/api/event";

const items = ref<HistoryItem[]>([]);
const selectedId = ref("");
const loading = ref(false);
const keyword = ref("");
const modeFilter = ref("all");
const favOnly = ref(false);
const dateFilter = ref<"all" | "today" | "7d" | "30d">("all");
const profileFilter = ref("all");
const langFilter = ref("all");
const exporting = ref(false);
const retranslating = ref(false);
// 多选模式
const selectMode = ref(false);
const checked = ref<Record<string, boolean>>({});
let un: UnlistenFn | null = null;

const MODE_FILTERS = [
  { value: "all", label: "全部" },
  { value: "text", label: "输入翻译" },
  { value: "selection", label: "划词翻译" },
  { value: "screenshot", label: "截图翻译" },
  { value: "ocr", label: "截图 OCR" },
  { value: "clipboard", label: "剪贴板翻译" },
];

const DATE_FILTERS = [
  { value: "all", label: "全部时间" },
  { value: "today", label: "今天" },
  { value: "7d", label: "近 7 天" },
  { value: "30d", label: "近 30 天" },
];

const profileOptions = computed(() => {
  const set = new Set<string>();
  items.value.forEach((it) => {
    if (it.profile_name?.trim()) set.add(it.profile_name);
  });
  return Array.from(set);
});

const langOptions = computed(() => {
  const set = new Set<string>();
  items.value.forEach((it) => {
    if (it.from && it.from !== "auto") set.add(it.from);
    if (it.to) set.add(it.to);
  });
  return Array.from(set).sort();
});

function dateThreshold(kind: "today" | "7d" | "30d"): number {
  if (kind === "today") {
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d.getTime();
  }
  const days = kind === "7d" ? 7 : 30;
  return Date.now() - days * 24 * 3600 * 1000;
}

const filtered = computed(() => {
  const kw = keyword.value.trim().toLowerCase();
  const threshold =
    dateFilter.value === "all" ? 0 : dateThreshold(dateFilter.value as "today" | "7d" | "30d");
  return items.value.filter((it) => {
    if (modeFilter.value !== "all" && it.mode !== modeFilter.value) return false;
    if (favOnly.value && !it.favorite) return false;
    if (profileFilter.value !== "all" && it.profile_name !== profileFilter.value) return false;
    if (langFilter.value !== "all" && it.from !== langFilter.value && it.to !== langFilter.value) {
      return false;
    }
    if (threshold > 0 && it.ts < threshold) return false;
    if (!kw) return true;
    return [it.source, it.translation, it.ocr_text ?? ""].some((s) =>
      s.toLowerCase().includes(kw)
    );
  });
});

const checkedIds = computed(() =>
  Object.keys(checked.value).filter((id) => checked.value[id])
);

const selected = computed(
  () => filtered.value.find((i) => i.id === selectedId.value) ?? filtered.value[0] ?? null
);

async function reload() {
  loading.value = true;
  try {
    items.value = await api.listHistory();
    if (!items.value.some((i) => i.id === selectedId.value)) {
      selectedId.value = items.value[0]?.id ?? "";
    }
    // 清理已不存在的勾选状态
    const exist = new Set(items.value.map((i) => i.id));
    for (const id of Object.keys(checked.value)) {
      if (!exist.has(id)) delete checked.value[id];
    }
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    loading.value = false;
  }
}

onMounted(async () => {
  await reload();
  un = await onEvent<void>(EVT.historyChanged, () => reload());
});

onUnmounted(() => {
  un?.();
});

function formatTime(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getMonth() + 1}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function shotUrl(it: HistoryItem): string {
  return it.crop_file ? convertFileSrc(it.crop_file, "lingo") : "";
}

async function copy(text: string, tip: string) {
  if (!text) return;
  try {
    await api.copyText(text);
    ElMessage.success(tip);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function removeItem(it: HistoryItem) {
  try {
    await api.deleteHistory(it.id);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function toggleFav(it: HistoryItem) {
  try {
    await api.toggleHistoryFavorite(it.id);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function retranslateShot(it: HistoryItem) {
  if (!it.crop_file || retranslating.value) return;
  retranslating.value = true;
  try {
    await api.retranslateCrop(it.crop_file);
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    retranslating.value = false;
  }
}

function toggleSelectMode() {
  selectMode.value = !selectMode.value;
  if (!selectMode.value) checked.value = {};
}

function toggleChecked(id: string) {
  checked.value = { ...checked.value, [id]: !checked.value[id] };
}

function selectAllFiltered() {
  const next: Record<string, boolean> = {};
  filtered.value.forEach((it) => (next[it.id] = true));
  checked.value = next;
}

async function removeChecked() {
  const ids = checkedIds.value;
  if (!ids.length) return;
  try {
    await ElMessageBox.confirm(`确定删除所选 ${ids.length} 条记录吗？`, "批量删除", {
      confirmButtonText: "删除",
      cancelButtonText: "取消",
      type: "warning",
    });
  } catch {
    return;
  }
  try {
    const n = await api.deleteHistoryBatch(ids);
    checked.value = {};
    selectMode.value = false;
    ElMessage.success(`已删除 ${n} 条记录`);
  } catch (e) {
    ElMessage.error(String(e));
  }
}

async function exportAs(format: string) {
  if (!filtered.value.length || exporting.value) return;
  const fmt = format === "csv" || format === "json" ? format : "md";
  exporting.value = true;
  try {
    const path = await api.exportHistory(filtered.value, fmt);
    if (!path) return; // 用户取消
    ElMessage.success({ message: `已导出 ${filtered.value.length} 条到 ${path}`, duration: 4000 });
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    exporting.value = false;
  }
}

async function clearAll() {
  try {
    await ElMessageBox.confirm("确定清空全部历史记录吗？", "清空历史", {
      confirmButtonText: "清空",
      cancelButtonText: "取消",
      type: "warning",
    });
  } catch {
    return;
  }
  try {
    await api.clearHistory();
    ElMessage.success("已清空");
  } catch (e) {
    ElMessage.error(String(e));
  }
}
</script>

<template>
  <div class="history-page">
    <!-- 左：列表 -->
    <section class="hist-list">
      <div class="hist-toolbar">
        <div class="hist-toolbar-row">
          <template v-if="!selectMode">
            <span class="hist-count">{{ filtered.length }} / {{ items.length }} 条</span>
            <div class="hist-toolbar-actions">
              <button class="text-btn" :disabled="!items.length" @click="toggleSelectMode">
                多选
              </button>
              <el-dropdown
                trigger="click"
                :disabled="!filtered.length || exporting"
                @command="exportAs"
              >
                <button class="text-btn" :disabled="!filtered.length || exporting">导出</button>
                <template #dropdown>
                  <el-dropdown-menu>
                    <el-dropdown-item command="md">导出为 Markdown</el-dropdown-item>
                    <el-dropdown-item command="csv">导出为 CSV</el-dropdown-item>
                    <el-dropdown-item command="json">导出为 JSON</el-dropdown-item>
                  </el-dropdown-menu>
                </template>
              </el-dropdown>
              <button class="text-btn" :disabled="loading" @click="reload">刷新</button>
              <button class="text-btn" :disabled="!items.length" @click="clearAll">清空</button>
            </div>
          </template>
          <template v-else>
            <span class="hist-count">已选 {{ checkedIds.length }} 条</span>
            <div class="hist-toolbar-actions">
              <button class="text-btn" :disabled="!filtered.length" @click="selectAllFiltered">
                全选
              </button>
              <button
                class="text-btn danger"
                :disabled="!checkedIds.length"
                @click="removeChecked"
              >
                删除
              </button>
              <button class="text-btn" @click="toggleSelectMode">完成</button>
            </div>
          </template>
        </div>
        <div class="hist-toolbar-row">
          <el-input
            v-model="keyword"
            size="small"
            placeholder="搜索原文 / 译文"
            clearable
            class="hist-search"
          />
          <el-select v-model="modeFilter" size="small" class="hist-filter">
            <el-option v-for="m in MODE_FILTERS" :key="m.value" :label="m.label" :value="m.value" />
          </el-select>
          <button
            class="hist-fav-btn"
            :class="{ on: favOnly }"
            title="只看收藏"
            @click="favOnly = !favOnly"
          >
            ★
          </button>
        </div>
        <div class="hist-toolbar-row">
          <el-select v-model="dateFilter" size="small" class="hist-filter-flex">
            <el-option v-for="d in DATE_FILTERS" :key="d.value" :label="d.label" :value="d.value" />
          </el-select>
          <el-select v-model="langFilter" size="small" class="hist-filter-flex">
            <el-option label="全部语言" value="all" />
            <el-option v-for="l in langOptions" :key="l" :label="langLabel(l)" :value="l" />
          </el-select>
        </div>
        <div class="hist-toolbar-row">
          <el-select v-model="profileFilter" size="small" class="hist-filter-flex">
            <el-option label="全部供应商" value="all" />
            <el-option v-for="p in profileOptions" :key="p" :label="p" :value="p" />
          </el-select>
        </div>
      </div>
      <div class="hist-items">
        <el-empty
          v-if="!filtered.length"
          class="hist-empty"
          :description="items.length ? '没有匹配的记录' : '暂无翻译记录'"
          :image-size="52"
        />
        <button
          v-for="it in filtered"
          :key="it.id"
          class="hist-item"
          :class="{
            active: selected?.id === it.id,
            checked: selectMode && !!checked[it.id],
          }"
          @click="selectMode ? toggleChecked(it.id) : (selectedId = it.id)"
        >
          <div v-if="selectMode" class="hist-check" :class="{ on: !!checked[it.id] }">
            <span v-if="checked[it.id]">✓</span>
          </div>
          <div class="hist-item-body">
            <div v-if="it.crop_file" class="hist-thumb">
              <img :src="shotUrl(it)" alt="" />
            </div>
            <div class="hist-item-main">
              <div class="hist-item-top">
                <span class="mode-dot" :class="'mode-' + it.mode"></span>
                <span class="hist-mode">{{ MODE_LABEL[it.mode] ?? it.mode }}</span>
                <span class="hist-time">{{ formatTime(it.ts) }}</span>
                <span
                  class="hist-fav"
                  :class="{ on: it.favorite }"
                  title="收藏"
                  @click.stop="toggleFav(it)"
                >
                  {{ it.favorite ? "★" : "☆" }}
                </span>
              </div>
              <div class="hist-source">{{ it.source || "（截图）" }}</div>
              <div v-if="it.translation" class="hist-trans">{{ it.translation }}</div>
            </div>
          </div>
        </button>
      </div>
    </section>

    <!-- 右：详情 -->
    <section class="hist-detail">
      <template v-if="selected">
        <header class="detail-head">
          <div>
            <div class="detail-title">
              <span>{{ MODE_LABEL[selected.mode] ?? selected.mode }}</span>
              <span v-if="selected.favorite" class="detail-fav">★ 已收藏</span>
            </div>
            <div class="detail-meta">
              {{ selected.profile_name || "未知供应商" }} ·
              <template v-if="selected.mode === 'ocr'">
                {{ langLabel(selected.from || "auto") }}
              </template>
              <template v-else>
                {{ langLabel(selected.from || "auto") }} → {{ langLabel(selected.to) }}
              </template>
            </div>
          </div>
          <div class="row-gap">
            <el-button size="small" @click="toggleFav(selected)">
              {{ selected.favorite ? "取消收藏" : "收藏" }}
            </el-button>
            <el-button
              size="small"
              :disabled="!selected.source"
              @click="copy(selected.source, selected.mode === 'ocr' ? '已复制识别文字' : '已复制原文')"
            >
              {{ selected.mode === "ocr" ? "复制识别文字" : "复制原文" }}
            </el-button>
            <el-button
              v-if="selected.mode !== 'ocr'"
              size="small"
              type="primary"
              :disabled="!selected.translation"
              @click="copy(selected.translation, '已复制译文')"
            >
              复制译文
            </el-button>
            <el-button
              v-if="selected.crop_file"
              size="small"
              :loading="retranslating"
              @click="retranslateShot(selected)"
            >
              重新翻译截图
            </el-button>
            <el-button size="small" text type="danger" @click="removeItem(selected)">删除</el-button>
          </div>
        </header>

        <div v-if="selected.crop_file" class="detail-shot">
          <el-image
            :src="shotUrl(selected)"
            :preview-src-list="[shotUrl(selected)]"
            fit="contain"
            :preview-teleported="true"
          />
        </div>

        <div class="detail-section">
          <div class="detail-label">{{ selected.mode === "ocr" ? "识别文字" : "原文" }}</div>
          <div class="detail-text">{{ selected.source || "（截图）" }}</div>
        </div>

        <template
          v-if="selected.ocr_text && selected.ocr_text !== selected.source && selected.mode !== 'ocr'"
        >
          <div class="detail-divider"></div>
          <div class="detail-section">
            <div class="detail-label">OCR 文本</div>
            <div class="detail-text">{{ selected.ocr_text }}</div>
          </div>
        </template>

        <template v-if="selected.mode !== 'ocr'">
          <div class="detail-divider"></div>
          <div class="detail-section result">
            <div class="detail-label">译文</div>
            <div class="detail-text">{{ selected.translation }}</div>
          </div>
        </template>
      </template>

      <div v-else class="detail-empty">
        <div class="detail-empty-mark">译</div>
        <div>选择记录查看详情</div>
      </div>
    </section>
  </div>
</template>
