<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from "vue";
import { convertFileSrc } from "@tauri-apps/api/core";
import type { UnlistenFn } from "@tauri-apps/api/event";
import * as api from "../lib/api";
import { onEvent, EVT } from "../lib/events";
import type { OverlayInit, PickCandidate } from "../lib/types";

interface HoverRect {
  left: number;
  top: number;
  width: number;
  height: number;
  label: string;
  kind: string;
}

// 悬停探测节流间隔（毫秒）
const PICK_INTERVAL = 70;

const init = ref<OverlayInit | null>(null);
const imgUrl = ref("");

// 框选坐标（CSS 像素，相对当前 overlay 窗口）
const dragging = ref(false);
const startX = ref(0);
const startY = ref(0);
const curX = ref(0);
const curY = ref(0);
let downX = 0;
let downY = 0;
let downHover: HoverRect | null = null;
let finishing = false;
let readySent = false;
let readyTimer: number | null = null;

// 光标下的候选层级链（由内到外，CSS 像素）
const candidates = ref<HoverRect[]>([]);
const levelIndex = ref(0);
// 命中窗口占满屏幕且没有候选时提示用户拖动框选
const fullscreenEmpty = ref(false);
// 用户关闭了窗口吸附（后端返回空结果）时仅提示拖动框选
const snapDisabled = ref(false);
let candidatesSig = "";
let pickSeq = 0;
let pickBusy = false;
let pickTimer: number | null = null;
let pickPendingPos: { x: number; y: number } | null = null;
let lastPickAt = 0;

// 控件链异步补齐：快路径先高亮整窗/内容区，UIA 控件结果到达后再收紧到控件
let ctrlBusy = false;
let ctrlPending: {
  info: OverlayInit;
  px: number;
  py: number;
  seq: number;
  hwnd: number;
  contentHwnd: number;
} | null = null;
// 当前快路径结果（不含控件），控件回包后与控件链合并重绘
let lastFastCss: HoverRect[] = [];
let lastFullscreen = false;
// 最近一次同窗口的控件链结果（物理矩形）：指针在同一控件内移动时先复用，减少高亮闪烁
let cachedControls: { info: OverlayInit; hwnd: number; rects: PickCandidate[] } | null = null;

const hoverRect = computed<HoverRect | null>(() => {
  if (dragging.value) return null;
  const list = candidates.value;
  if (!list.length) return null;
  return list[Math.min(levelIndex.value, list.length - 1)] ?? null;
});

// 高亮标签贴在高亮框上方；贴近屏幕顶部时改放到框内，避免被裁掉
const hoverLabelStyle = computed(() => {
  const h = hoverRect.value;
  if (!h) return {};
  if (h.top < 32) return { top: "4px", left: "4px" };
  return {};
});

/** 通知后端可以显示遮罩窗口（只发一次） */
function notifyReady() {
  if (readySent) return;
  readySent = true;
  if (readyTimer !== null) {
    window.clearTimeout(readyTimer);
    readyTimer = null;
  }
  void api.overlayReady().catch(() => {});
}

/** 截图加载并绘制完成后再显示窗口，避免显示瞬间的黑屏/白屏闪烁 */
function onImgLoad() {
  requestAnimationFrame(() => requestAnimationFrame(() => notifyReady()));
}

const rect = computed(() => {
  const x1 = Math.min(startX.value, curX.value);
  const y1 = Math.min(startY.value, curY.value);
  const x2 = Math.max(startX.value, curX.value);
  const y2 = Math.max(startY.value, curY.value);
  return { left: x1, top: y1, width: x2 - x1, height: y2 - y1, right: x2, bottom: y2 };
});

const hasSelection = computed(() => dragging.value && rect.value.width > 0 && rect.value.height > 0);

const hintText = computed(() => {
  const mode = init.value?.mode === "screenshot_ocr" ? "截图 OCR" : "截图翻译";
  if (snapDisabled.value && !dragging.value) {
    return `${mode} · 拖动框选，Esc 取消`;
  }
  if (fullscreenEmpty.value && !dragging.value) {
    return `${mode} · 当前窗口占满屏幕，请拖动框选，Esc 取消`;
  }
  const multi = candidates.value.length > 1;
  return `${mode} · 点击选中${multi ? " · 滚轮/Tab 切换层级" : ""} / 拖动框选，Esc 取消`;
});

/** CSS 像素 → 物理像素的缩放系数 */
function factorX(): number {
  const i = init.value;
  if (!i) return 1;
  return i.width / Math.max(window.innerWidth, 1);
}

function factorY(): number {
  const i = init.value;
  if (!i) return 1;
  return i.height / Math.max(window.innerHeight, 1);
}

/** 物理屏幕矩形 → 遮罩内的 CSS 矩形（裁剪到视口范围） */
function toCssRect(info: OverlayInit, c: PickCandidate): HoverRect | null {
  const fx = info.width / Math.max(window.innerWidth, 1);
  const fy = info.height / Math.max(window.innerHeight, 1);
  let left = (c.x - info.x) / fx;
  let top = (c.y - info.y) / fy;
  let width = c.width / fx;
  let height = c.height / fy;
  const right = Math.min(left + width, window.innerWidth);
  const bottom = Math.min(top + height, window.innerHeight);
  left = Math.max(left, 0);
  top = Math.max(top, 0);
  width = right - left;
  height = bottom - top;
  if (width < 4 || height < 4) return null;
  return { left, top, width, height, label: c.label, kind: c.kind };
}

function resetCandidates() {
  candidates.value = [];
  fullscreenEmpty.value = false;
  candidatesSig = "";
  levelIndex.value = 0;
  lastFastCss = [];
  lastFullscreen = false;
  cachedControls = null;
}

function resetSnapState() {
  resetCandidates();
  snapDisabled.value = false;
}

function clearPickSchedule() {
  pickPendingPos = null;
  if (pickTimer !== null) {
    window.clearTimeout(pickTimer);
    pickTimer = null;
  }
}

/** 应用新的候选层级链：去重并按矩形签名判断是否需要重置层级 */
function applyCandidates(list: HoverRect[]) {
  const merged: HoverRect[] = [];
  for (const r of list) {
    const dup = merged.some(
      (m) =>
        Math.abs(m.left - r.left) <= 1 &&
        Math.abs(m.top - r.top) <= 1 &&
        Math.abs(m.width - r.width) <= 1 &&
        Math.abs(m.height - r.height) <= 1
    );
    if (!dup) merged.push(r);
  }
  const sig = merged
    .map(
      (r) =>
        `${Math.round(r.left)},${Math.round(r.top)},${Math.round(r.width)},${Math.round(r.height)}`
    )
    .join("|");
  if (sig !== candidatesSig) {
    candidatesSig = sig;
    levelIndex.value = 0;
  }
  candidates.value = merged;
  fullscreenEmpty.value = merged.length === 0 && lastFullscreen;
  if (levelIndex.value >= merged.length) levelIndex.value = 0;
}

/** 快路径探测：立即高亮整窗/内容区，随后异步补查 UIA 控件链收紧到控件 */
async function pickAt(cssX: number, cssY: number) {
  const info = init.value;
  if (!info || finishing) return;
  const fx = info.width / Math.max(window.innerWidth, 1);
  const fy = info.height / Math.max(window.innerHeight, 1);
  const px = Math.round(info.x + cssX * fx);
  const py = Math.round(info.y + cssY * fy);
  const seq = ++pickSeq;
  try {
    const res = await api.pickCandidatesAt(px, py, info);
    if (seq !== pickSeq || init.value !== info) return;
    if (!res) {
      resetCandidates();
      snapDisabled.value = true;
      return;
    }
    snapDisabled.value = false;
    lastFullscreen = res.fullscreen;
    const fastCss: HoverRect[] = [];
    for (const c of res.candidates) {
      const r = toCssRect(info, c);
      if (r) fastCss.push(r);
    }
    // 同一窗口内移动时，先复用上一轮包含当前光标的控件，避免高亮反复回退
    const reusableCss: HoverRect[] = [];
    if (cachedControls && cachedControls.info === info && cachedControls.hwnd === res.hwnd) {
      for (const c of cachedControls.rects) {
        if (px >= c.x && px < c.x + c.width && py >= c.y && py < c.y + c.height) {
          const r = toCssRect(info, c);
          if (r) reusableCss.push(r);
        }
      }
    }
    lastFastCss = fastCss;
    applyCandidates([...reusableCss, ...fastCss]);
    if (!res.in_titlebar && res.hwnd) {
      scheduleControls(info, px, py, seq, res.hwnd, res.content_hwnd);
    }
  } catch {
    // 探测失败保持上次候选，不影响框选
  }
}

/** 调度异步控件查询：同一时间仅一个请求在途，始终以最新位置为准 */
function scheduleControls(
  info: OverlayInit,
  px: number,
  py: number,
  seq: number,
  hwnd: number,
  contentHwnd: number
) {
  ctrlPending = { info, px, py, seq, hwnd, contentHwnd };
  void runControls();
}

async function runControls() {
  if (ctrlBusy || !ctrlPending) return;
  const job = ctrlPending;
  ctrlPending = null;
  ctrlBusy = true;
  try {
    const controls = await api.pickControlsAt(job.px, job.py, job.info, job.hwnd, job.contentHwnd);
    if (job.seq !== pickSeq || init.value !== job.info || finishing) return;
    cachedControls = { info: job.info, hwnd: job.hwnd, rects: controls };
    const ctrlCss: HoverRect[] = [];
    for (const c of controls) {
      const r = toCssRect(job.info, c);
      if (r) ctrlCss.push(r);
    }
    // 控件链（由内到外）插到快路径候选之前；全部为空时保持现状
    if (ctrlCss.length) {
      applyCandidates([...ctrlCss, ...lastFastCss]);
    }
  } catch {
    // 控件查询失败保持快路径候选
  } finally {
    ctrlBusy = false;
    if (ctrlPending) void runControls();
  }
}

/** 节流调度悬停探测：同一时间只允许一个探测请求在途 */
function schedulePick(cssX: number, cssY: number) {
  pickPendingPos = { x: cssX, y: cssY };
  if (pickBusy) return;
  const now = performance.now();
  const wait = Math.max(0, PICK_INTERVAL - (now - lastPickAt));
  if (wait <= 0) {
    void runPendingPick();
    return;
  }
  if (pickTimer === null) {
    pickTimer = window.setTimeout(() => {
      pickTimer = null;
      void runPendingPick();
    }, wait);
  }
}

async function runPendingPick() {
  if (pickBusy || !pickPendingPos) return;
  const pos = pickPendingPos;
  pickPendingPos = null;
  pickBusy = true;
  lastPickAt = performance.now();
  try {
    await pickAt(pos.x, pos.y);
  } finally {
    pickBusy = false;
    const next = currentPendingPos();
    if (next) schedulePick(next.x, next.y);
  }
}

function currentPendingPos() {
  return pickPendingPos;
}

/** 点击时若尚无高亮候选（如首次点击），同步探测一次取最内层候选 */
async function pickFirstCss(cssX: number, cssY: number): Promise<HoverRect | null> {
  const info = init.value;
  if (!info || finishing) return null;
  const fx = info.width / Math.max(window.innerWidth, 1);
  const fy = info.height / Math.max(window.innerHeight, 1);
  const px = Math.round(info.x + cssX * fx);
  const py = Math.round(info.y + cssY * fy);
  try {
    const res = await api.pickCandidatesAt(px, py, info);
    if (!res || !res.candidates.length) return null;
    return toCssRect(info, res.candidates[0]);
  } catch {
    return null;
  }
}

let unlistenInit: UnlistenFn | null = null;

function applyInit(info: OverlayInit) {
  if (init.value && init.value.file === info.file && init.value.session_id === info.session_id) {
    return;
  }
  finishing = false;
  dragging.value = false;
  downHover = null;
  pickSeq++;
  ctrlPending = null;
  clearPickSchedule();
  resetSnapState();
  readySent = false;
  if (readyTimer !== null) {
    window.clearTimeout(readyTimer);
    readyTimer = null;
  }
  init.value = info;
  imgUrl.value = convertFileSrc(info.file, "lingo");
  // 兜底：图片加载异常时也要显示遮罩，避免窗口一直隐藏
  readyTimer = window.setTimeout(() => notifyReady(), 900);
  // 首帧预探测：按触发截图时的光标位置直接出高亮，无需先移动鼠标
  const fx = info.width / Math.max(window.innerWidth, 1);
  const fy = info.height / Math.max(window.innerHeight, 1);
  const cssX = (info.cursor_x - info.x) / fx;
  const cssY = (info.cursor_y - info.y) / fy;
  if (cssX >= 0 && cssY >= 0 && cssX < window.innerWidth && cssY < window.innerHeight) {
    schedulePick(cssX, cssY);
  }
}

onMounted(async () => {
  window.addEventListener("keydown", onKeydown);
  // overlay://init 是全局广播事件（多显示器时所有遮罩窗口都会收到），
  // 这里不直接使用广播负载，而是按本窗口 label 重新拉取自己的初始化数据，避免串窗
  unlistenInit = await onEvent<OverlayInit>(EVT.overlayInit, () => {
    void api
      .overlayInit()
      .then((info) => {
        if (info) applyInit(info);
      })
      .catch(() => {});
  });
  try {
    const info = await api.overlayInit();
    if (info) applyInit(info);
  } catch (e) {
    // 预创建的遮罩窗口在空闲时没有初始化数据，属于正常情况，等待 overlay://init 事件即可
    console.warn("初始化截图失败", e);
  }
});

onUnmounted(() => {
  window.removeEventListener("keydown", onKeydown);
  unlistenInit?.();
  clearPickSchedule();
  if (readyTimer !== null) {
    window.clearTimeout(readyTimer);
    readyTimer = null;
  }
});

function cycleLevel(delta: number) {
  const n = candidates.value.length;
  if (n <= 1) return;
  levelIndex.value = (levelIndex.value + delta + n) % n;
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === "Escape") {
    e.preventDefault();
    finishing = true;
    clearPickSchedule();
    void api.cancelScreenshot().catch(() => {});
    return;
  }
  if (e.key === "Tab" && !dragging.value) {
    e.preventDefault();
    cycleLevel(e.shiftKey ? -1 : 1);
  }
}

function onWheel(e: WheelEvent) {
  if (dragging.value || candidates.value.length <= 1) return;
  e.preventDefault();
  cycleLevel(e.deltaY > 0 ? 1 : -1);
}

function onMouseDown(e: MouseEvent) {
  if (e.button !== 0 || finishing) return;
  dragging.value = true;
  downX = e.clientX;
  downY = e.clientY;
  downHover = hoverRect.value;
  pickSeq++;
  ctrlPending = null;
  clearPickSchedule();
  startX.value = e.clientX;
  startY.value = e.clientY;
  curX.value = e.clientX;
  curY.value = e.clientY;
}

function onMouseMove(e: MouseEvent) {
  if (dragging.value) {
    curX.value = e.clientX;
    curY.value = e.clientY;
    return;
  }
  schedulePick(e.clientX, e.clientY);
}

function onMouseLeave() {
  if (dragging.value) return;
  pickSeq++;
  ctrlPending = null;
  clearPickSchedule();
  resetCandidates();
}

/** 提交选区（CSS 像素） */
async function submitRect(leftCss: number, topCss: number, widthCss: number, heightCss: number) {
  const i = init.value;
  if (!i || finishing) return;
  const fx = factorX();
  const fy = factorY();
  const x = Math.round(leftCss * fx);
  const y = Math.round(topCss * fy);
  const width = Math.round(widthCss * fx);
  const height = Math.round(heightCss * fy);
  if (width < 6 || height < 6) return;
  finishing = true;
  try {
    await api.finishSelection({
      sessionId: i.session_id,
      monitorIndex: i.monitor_index,
      x,
      y,
      width,
      height,
    });
  } catch (e) {
    console.error("框选处理失败", e);
    await api.cancelScreenshot().catch(() => {});
  }
}

async function onMouseUp(e: MouseEvent) {
  if (!dragging.value) return;
  dragging.value = false;
  const dx = curX.value - downX;
  const dy = curY.value - downY;
  if (Math.hypot(dx, dy) < 6) {
    // 点击（未拖动）：选中当前高亮的候选区域（窗口/内容区/控件）
    let target = downHover;
    downHover = null;
    if (!target) {
      target = await pickFirstCss(e.clientX, e.clientY);
    }
    if (target) {
      await submitRect(target.left, target.top, target.width, target.height);
      return;
    }
    return;
  }
  downHover = null;
  const r = rect.value;
  await submitRect(r.left, r.top, r.width, r.height);
}
</script>

<template>
  <div
    class="overlay-root"
    @mousedown="onMouseDown"
    @mousemove="onMouseMove"
    @mouseup="onMouseUp"
    @mouseleave="onMouseLeave"
    @wheel="onWheel"
  >
    <img
      v-if="imgUrl"
      class="overlay-img"
      :src="imgUrl"
      draggable="false"
      alt=""
      @load="onImgLoad"
      @error="notifyReady"
    />

    <!-- 窗口/控件吸附高亮 -->
    <div
      v-if="hoverRect"
      class="overlay-hover"
      :class="hoverRect.kind"
      :style="{
        left: hoverRect.left + 'px',
        top: hoverRect.top + 'px',
        width: hoverRect.width + 'px',
        height: hoverRect.height + 'px',
      }"
    >
      <div class="overlay-hover-title" :style="hoverLabelStyle">
        <span v-if="candidates.length > 1" class="overlay-hover-level">
          {{ Math.min(levelIndex, candidates.length - 1) + 1 }}/{{ candidates.length }}
        </span>
        <span class="overlay-hover-label">{{ hoverRect.label }}</span>
        <span class="overlay-hover-size">
          {{ Math.round(hoverRect.width) }} × {{ Math.round(hoverRect.height) }}
        </span>
      </div>
    </div>

    <!-- 暗色遮罩（四块） -->
    <template v-if="hasSelection">
      <div
        class="overlay-mask"
        :style="{ left: '0px', top: '0px', width: '100%', height: rect.top + 'px' }"
      />
      <div
        class="overlay-mask"
        :style="{
          left: '0px',
          top: rect.bottom + 'px',
          width: '100%',
          height: `calc(100% - ${rect.bottom}px)`,
        }"
      />
      <div
        class="overlay-mask"
        :style="{
          left: '0px',
          top: rect.top + 'px',
          width: rect.left + 'px',
          height: rect.height + 'px',
        }"
      />
      <div
        class="overlay-mask"
        :style="{
          left: rect.right + 'px',
          top: rect.top + 'px',
          width: `calc(100% - ${rect.right}px)`,
          height: rect.height + 'px',
        }"
      />

      <!-- 选框 -->
      <div
        class="overlay-selection"
        :style="{
          left: rect.left + 'px',
          top: rect.top + 'px',
          width: rect.width + 'px',
          height: rect.height + 'px',
        }"
      >
        <div class="overlay-size">{{ Math.round(rect.width) }} × {{ Math.round(rect.height) }}</div>
      </div>
    </template>

    <div class="overlay-hint">{{ hintText }}</div>
  </div>
</template>
