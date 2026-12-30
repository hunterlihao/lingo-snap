//! 截图时的窗口/控件探测：
//! - 快路径按 Z 序实时命中光标下的顶层窗口（DWM 视觉边界），给出由内到外的候选层级链
//!   （子窗口 → 内容区 → 整窗），毫秒级返回；
//! - UIA 控件链由独立异步命令查询（常驻超时熔断），结果回包后再合并为更内层候选，
//!   避免无响应窗口阻塞高亮。

use serde::Serialize;

/// 控件查询超时（毫秒）：超过该耗时的窗口会被暂时拉黑，跳过 UIA 只保留快路径候选
pub const CONTROL_TIMEOUT_MS: u64 = 700;

/// 候选最小边长（物理像素）：文本框、工具条按钮等控件高度常低至 20px 左右，
/// 因此只过滤极小的噪声区域，不能用 24px 之类的大阈值
const MIN_CANDIDATE_SIZE: i32 = 8;

/// 候选区域（物理屏幕像素坐标）
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PickCandidate {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// window（整窗）/ content（内容区、子窗口）/ control（UIA 控件）
    pub kind: String,
    pub label: String,
}

/// 光标处的探测结果
#[derive(Debug, Clone, Serialize)]
pub struct PickResult {
    /// 由内到外的候选区域（最内层优先）
    pub candidates: Vec<PickCandidate>,
    /// 光标下的顶层窗口是否占满屏幕（最大化/全屏）
    pub fullscreen: bool,
    /// 光标是否位于窗口标题栏或边框
    pub in_titlebar: bool,
    /// 命中的顶层窗口句柄（供异步控件查询关联）
    pub hwnd: i64,
    /// 命中的最内层子窗口句柄（如 Chromium 渲染窗口），无则为 0
    pub content_hwnd: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Rect {
    fn width(&self) -> i32 {
        self.right - self.left
    }

    fn height(&self) -> i32 {
        self.bottom - self.top
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    fn intersect(&self, other: Rect) -> Option<Rect> {
        let r = Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (r.right > r.left && r.bottom > r.top).then_some(r)
    }

    fn approx_eq(&self, other: Rect) -> bool {
        (self.left - other.left).abs() <= 2
            && (self.top - other.top).abs() <= 2
            && (self.right - other.right).abs() <= 2
            && (self.bottom - other.bottom).abs() <= 2
    }
}

/// 窗口矩形是否完整覆盖显示器（无边框全屏窗口）
fn covers_monitor(win: Rect, mon: Rect) -> bool {
    win.left <= mon.left
        && win.top <= mon.top
        && win.right >= mon.right
        && win.bottom >= mon.bottom
}

/// 判断进程名是否在排除列表中（忽略大小写，可带或不带 .exe）
fn is_excluded_proc(proc_name: &str, excludes: &[String]) -> bool {
    let name = proc_name.trim().to_lowercase();
    if name.is_empty() {
        return false;
    }
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    excludes.iter().any(|e| {
        let e = e.trim().to_lowercase();
        if e.is_empty() {
            return false;
        }
        let es = e.strip_suffix(".exe").unwrap_or(&e);
        es == stem
    })
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i >= max {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn control_label(name: &str, ctype: &str) -> String {
    let name = name.trim();
    let ctype = ctype.trim();
    match (name.is_empty(), ctype.is_empty()) {
        (false, false) => format!("{}（{}）", truncate_chars(name, 16), ctype),
        (false, true) => truncate_chars(name, 20),
        (true, false) => ctype.to_string(),
        (true, true) => "控件".to_string(),
    }
}

/// 已知网页渲染子窗口的友好标签（Chromium/Electron/WebView2/IE）
fn web_content_label(class: &str) -> Option<String> {
    matches!(class, "Chrome_RenderWidgetHostHWND" | "Internet Explorer_Server")
        .then(|| "页面内容".to_string())
}

/// 收集候选区域：统一裁剪到显示器与窗口范围内、丢弃过小/不含光标的区域并去重
struct CandidateBuilder {
    cands: Vec<PickCandidate>,
    px: i32,
    py: i32,
    mon: Rect,
    win: Rect,
}

impl CandidateBuilder {
    fn new(px: i32, py: i32, mon: Rect, win: Rect) -> Self {
        Self {
            cands: Vec::new(),
            px,
            py,
            mon,
            win,
        }
    }

    fn add(&mut self, rect: Rect, kind: &str, label: String) {
        let Some(r) = rect
            .intersect(self.mon)
            .and_then(|r| r.intersect(self.win))
        else {
            return;
        };
        if r.width() < MIN_CANDIDATE_SIZE || r.height() < MIN_CANDIDATE_SIZE {
            return;
        }
        if !r.contains(self.px, self.py) {
            return;
        }
        let dup = self.cands.iter().any(|c| {
            Rect {
                left: c.x,
                top: c.y,
                right: c.x + c.width,
                bottom: c.y + c.height,
            }
            .approx_eq(r)
        });
        if dup {
            return;
        }
        self.cands.push(PickCandidate {
            x: r.left,
            y: r.top,
            width: r.width(),
            height: r.height(),
            kind: kind.to_string(),
            label,
        });
    }
}

#[cfg(windows)]
pub fn pick_candidates_at(
    px: i32,
    py: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
    exclude_procs: &[String],
) -> Option<PickResult> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::System::Threading::GetCurrentProcessId;

    if mon_w <= 0 || mon_h <= 0 {
        return None;
    }
    let mon = Rect {
        left: mon_x,
        top: mon_y,
        right: mon_x + mon_w,
        bottom: mon_y + mon_h,
    };
    if !mon.contains(px, py) {
        return None;
    }
    unsafe {
        let self_pid = GetCurrentProcessId();
        let hwnd = find_target_window(POINT { x: px, y: py }, self_pid, exclude_procs)?;
        let win_rect = dwm_bounds(hwnd)?;
        let clipped_win = win_rect.intersect(mon)?;
        // 最大化（IsZoomed）或无边框全屏（视觉边界覆盖整个显示器）
        let maximized = is_maximized_or_fullscreen(hwnd, clipped_win, mon);
        let client_rect = client_screen_rect(hwnd);
        let in_titlebar = client_rect.map(|c| !c.contains(px, py)).unwrap_or(false);
        let win_label = window_label(hwnd);
        let win_id = hwnd.0 as isize as i64;

        if in_titlebar {
            // 标题栏/边框：优先整窗（即使最大化也允许选整窗）
            let mut b = CandidateBuilder::new(px, py, mon, clipped_win);
            b.add(clipped_win, "window", win_label);
            return Some(PickResult {
                candidates: b.cands,
                fullscreen: maximized,
                in_titlebar: true,
                hwnd: win_id,
                content_hwnd: 0,
            });
        }

        let mut b = CandidateBuilder::new(px, py, mon, clipped_win);
        // 1. 子窗口链（最深层优先），同时记录最内层子窗口供 UIA 作为根节点尝试
        let child_chain = child_window_chain(hwnd, px, py);
        let content_hwnd = child_chain.first().map(|(_, _, h)| *h).unwrap_or(0);
        for (rect, label, _) in child_chain {
            // 与整窗等大的子窗口（如 Chromium 合成窗口）不单独作为候选，避免覆盖整窗标题
            if rect.approx_eq(clipped_win) {
                continue;
            }
            b.add(rect, "content", label);
        }
        // 2. 客户区内容区（有标题栏/边框时，客户区比整窗小）
        if let Some(cr) = client_rect {
            if let Some(cc) = cr.intersect(mon) {
                if !cc.approx_eq(clipped_win) && !cc.approx_eq(mon) {
                    b.add(cc, "content", "内容区".to_string());
                }
            }
        }
        // 3. 整窗：任何窗口都保留最外层的整窗候选（最大化窗口同样可选中，
        //    否则 Chromium 等无子控件/内容区与整窗等大的窗口会没有任何候选可高亮）
        b.add(clipped_win, "window", win_label);
        Some(PickResult {
            candidates: b.cands,
            fullscreen: maximized,
            in_titlebar: false,
            hwnd: win_id,
            content_hwnd,
        })
    }
}

/// 异步查询 UIA 控件链：返回由内到外的控件候选（已裁剪到窗口/显示器且包含光标）
#[cfg(windows)]
pub fn pick_controls_at(
    px: i32,
    py: i32,
    hwnd: i64,
    content_hwnd: i64,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
) -> Vec<PickCandidate> {
    if hwnd == 0 || mon_w <= 0 || mon_h <= 0 {
        return Vec::new();
    }
    let key = hwnd as isize;
    if guard::is_blocked(key) {
        return Vec::new();
    }
    let Some(_slot) = guard::try_enter() else {
        return Vec::new();
    };
    let started = std::time::Instant::now();
    let out = unsafe {
        uia_candidates(
            HWND(hwnd as *mut core::ffi::c_void),
            HWND(content_hwnd as *mut core::ffi::c_void),
            px,
            py,
            mon_x,
            mon_y,
            mon_w,
            mon_h,
        )
    };
    if started.elapsed() >= guard::slow_query() {
        guard::block(key);
    }
    out
}

/// 命令超时后立即拉黑该窗口（30 秒内跳过 UIA 查询）
#[cfg(windows)]
pub fn block_controls(hwnd: i64) {
    if hwnd != 0 {
        guard::block(hwnd as isize);
    }
}

#[cfg(windows)]
mod guard {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const BLOCK_FOR: Duration = Duration::from_secs(30);
    const MAX_INFLIGHT: usize = 4;

    fn breaker() -> &'static Mutex<HashMap<isize, Instant>> {
        static MAP: OnceLock<Mutex<HashMap<isize, Instant>>> = OnceLock::new();
        MAP.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub fn slow_query() -> Duration {
        Duration::from_millis(super::CONTROL_TIMEOUT_MS)
    }

    pub fn is_blocked(hwnd: isize) -> bool {
        let mut map = breaker()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match map.get(&hwnd).copied() {
            Some(until) if Instant::now() < until => true,
            Some(_) => {
                map.remove(&hwnd);
                false
            }
            None => false,
        }
    }

    pub fn block(hwnd: isize) {
        let mut map = breaker()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(hwnd, Instant::now() + BLOCK_FOR);
    }

    fn inflight() -> &'static AtomicUsize {
        static N: OnceLock<AtomicUsize> = OnceLock::new();
        N.get_or_init(|| AtomicUsize::new(0))
    }

    /// 占用一个并发槽位，已满时返回 None（避免无响应窗口堆积大量查询线程）
    pub struct Slot;

    impl Drop for Slot {
        fn drop(&mut self) {
            inflight().fetch_sub(1, Ordering::AcqRel);
        }
    }

    pub fn try_enter() -> Option<Slot> {
        let n = inflight();
        loop {
            let cur = n.load(Ordering::Acquire);
            if cur >= MAX_INFLIGHT {
                return None;
            }
            if n.compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Some(Slot);
            }
        }
    }
}

#[cfg(windows)]
use windows::Win32::Foundation::{HWND, POINT, RECT};

/// 按 Z 序从顶层向底层找到光标下的第一个可拾取窗口
#[cfg(windows)]
unsafe fn find_target_window(pt: POINT, self_pid: u32, exclude_procs: &[String]) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{GetTopWindow, GetWindow, GW_HWNDNEXT};
    let mut cur = GetTopWindow(None).ok()?;
    loop {
        if is_pickable_window(cur, pt, self_pid, exclude_procs) {
            return Some(cur);
        }
        cur = GetWindow(cur, GW_HWNDNEXT).ok()?;
    }
}

#[cfg(windows)]
unsafe fn is_pickable_window(
    hwnd: HWND,
    pt: POINT,
    self_pid: u32,
    exclude_procs: &[String],
) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        GWL_EXSTYLE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    // 1. 便宜的可见性/最小化判断
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return false;
    }
    // 2. 先用 GetWindowRect 做包含预筛：绝大多数窗口在此淘汰，避免后续贵查询
    let mut raw = RECT::default();
    if GetWindowRect(hwnd, &mut raw).is_err() {
        return false;
    }
    let raw_rect = Rect {
        left: raw.left,
        top: raw.top,
        right: raw.right,
        bottom: raw.bottom,
    };
    if raw_rect.width() < 24 || raw_rect.height() < 24 || !raw_rect.contains(pt.x, pt.y) {
        return false;
    }
    // 3. 排除自身进程与用户配置的进程
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 || pid == self_pid {
        return false;
    }
    if !exclude_procs.is_empty() {
        if let Some(name) = process_name(pid) {
            if is_excluded_proc(&name, exclude_procs) {
                return false;
            }
        }
    }
    // 4. 样式过滤：工具窗口与点击穿透的透明覆盖层
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 || ex & WS_EX_TRANSPARENT.0 != 0 {
        return false;
    }
    // 5. Shell 窗口过滤
    let class_name = window_class(hwnd);
    if matches!(
        class_name.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "MultitaskingViewFrame"
            | "ForegroundStaging"
    ) {
        return false;
    }
    // 6. 排除 UWP 隐藏（cloaked）窗口
    let mut cloaked: u32 = 0;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut core::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return false;
    }
    // 7. DWM 视觉边界做精准包含判断（排除阴影造成的误命中）；DWM 查询失败则跳过
    let Some(vis) = dwm_bounds(hwnd) else {
        return false;
    };
    vis.width() >= 24 && vis.height() >= 24 && vis.contains(pt.x, pt.y)
}

/// DWM 扩展边框（不含不可见阴影）；查询失败返回 None
#[cfg(windows)]
unsafe fn dwm_bounds(hwnd: HWND) -> Option<Rect> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    let mut rect = RECT::default();
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut rect as *mut RECT as *mut core::ffi::c_void,
        std::mem::size_of::<RECT>() as u32,
    )
    .ok()?;
    let r = Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    (r.width() > 0 && r.height() > 0).then_some(r)
}

/// 最大化或全屏：IsZoomed 精确判定，叠加视觉边界覆盖整个显示器的无边框全屏窗口
#[cfg(windows)]
unsafe fn is_maximized_or_fullscreen(hwnd: HWND, clipped_win: Rect, mon: Rect) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::IsZoomed;
    IsZoomed(hwnd).as_bool() || covers_monitor(clipped_win, mon)
}

/// 客户区在屏幕坐标系中的矩形
#[cfg(windows)]
unsafe fn client_screen_rect(hwnd: HWND) -> Option<Rect> {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

    let mut rc = RECT::default();
    GetClientRect(hwnd, &mut rc).ok()?;
    if rc.right <= rc.left || rc.bottom <= rc.top {
        return None;
    }
    let mut tl = POINT {
        x: rc.left,
        y: rc.top,
    };
    let mut br = POINT {
        x: rc.right,
        y: rc.bottom,
    };
    let _ = ClientToScreen(hwnd, &mut tl);
    let _ = ClientToScreen(hwnd, &mut br);
    Some(Rect {
        left: tl.x,
        top: tl.y,
        right: br.x,
        bottom: br.y,
    })
}

#[cfg(windows)]
unsafe fn window_class(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 128];
    let len = GetClassNameW(hwnd, &mut buf).max(0) as usize;
    if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..len.min(buf.len())])
    }
}

#[cfg(windows)]
unsafe fn window_text(hwnd: HWND) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};
    let len = GetWindowTextLengthW(hwnd).max(0) as usize;
    if len == 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1).min(512)];
    let n = GetWindowTextW(hwnd, &mut buf).max(0) as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

#[cfg(windows)]
unsafe fn window_label(hwnd: HWND) -> String {
    let title = window_text(hwnd);
    let t = title.trim();
    if !t.is_empty() {
        return truncate_chars(t, 24);
    }
    let mut pid = 0u32;
    windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if let Some(name) = process_name(pid) {
        return truncate_chars(&name, 24);
    }
    "窗口".to_string()
}

#[cfg(windows)]
unsafe fn process_name(pid: u32) -> Option<String> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok =
        QueryFullProcessImageNameW(handle, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len)
            .is_ok();
    let _ = CloseHandle(handle);
    if !ok || len == 0 {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
    Some(base.to_string())
}

/// 子窗口链：逐层下钻光标所在的子窗口，返回由内到外的区域与句柄
#[cfg(windows)]
unsafe fn child_window_chain(hwnd: HWND, px: i32, py: i32) -> Vec<(Rect, String, i64)> {
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsWindowVisible, RealChildWindowFromPoint,
    };

    let mut out: Vec<(Rect, String, i64)> = Vec::new();
    let mut parent = hwnd;
    for _ in 0..8 {
        let mut pt = POINT { x: px, y: py };
        let _ = ScreenToClient(parent, &mut pt);
        let child = RealChildWindowFromPoint(parent, pt);
        if child.0.is_null() || child == parent {
            break;
        }
        if !IsWindowVisible(child).as_bool() {
            break;
        }
        // 子窗口没有 DWM 阴影，直接使用窗口矩形
        let mut rc = RECT::default();
        if GetWindowRect(child, &mut rc).is_err() {
            break;
        }
        let rect = Rect {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        };
        if rect.width() < MIN_CANDIDATE_SIZE
            || rect.height() < MIN_CANDIDATE_SIZE
            || !rect.contains(px, py)
        {
            break;
        }
        let cls = window_class(child);
        let title = window_text(child);
        let t = title.trim();
        let label = if let Some(l) = web_content_label(&cls) {
            l
        } else if !t.is_empty() {
            truncate_chars(t, 20)
        } else {
            "子区域".to_string()
        };
        out.push((rect, label, child.0 as isize as i64));
        parent = child;
    }
    out.reverse();
    out
}

/// 异步控件查询主体：优先把最内层子窗口（如 Chromium 渲染窗口）作为 UIA 根，
/// 拿不到控件链时回退顶层窗口根
#[cfg(windows)]
unsafe fn uia_candidates(
    top: HWND,
    content: HWND,
    px: i32,
    py: i32,
    mon_x: i32,
    mon_y: i32,
    mon_w: i32,
    mon_h: i32,
) -> Vec<PickCandidate> {
    let mon = Rect {
        left: mon_x,
        top: mon_y,
        right: mon_x + mon_w,
        bottom: mon_y + mon_h,
    };
    if !mon.contains(px, py) {
        return Vec::new();
    }
    let Some(win_rect) = dwm_bounds(top) else {
        return Vec::new();
    };
    let Some(clipped) = win_rect.intersect(mon) else {
        return Vec::new();
    };
    if !clipped.contains(px, py) {
        return Vec::new();
    }
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    let mut b = CandidateBuilder::new(px, py, mon, clipped);
    let mut roots: Vec<HWND> = Vec::new();
    let content_rect = {
        let mut rc = RECT::default();
        if !content.0.is_null() && content != top && GetWindowRect(content, &mut rc).is_ok() {
            Some(rc)
        } else {
            None
        }
    };
    let content_ok = content_rect.is_some()
        && matches!(
            window_class(content).as_str(),
            "Chrome_RenderWidgetHostHWND"
                | "Internet Explorer_Server"
                | "Chrome_WidgetWin_0"
                | "Chrome_WidgetWin_1"
        );
    if content_ok {
        roots.push(content);
    }
    roots.push(top);
    for root in roots {
        let chain = uia_control_chain(root, win_rect, px, py);
        if !chain.is_empty() {
            for (rect, label) in chain {
                b.add(rect, "control", label);
            }
            break;
        }
    }
    b.cands
}

/// 从目标窗口的 UIA 根元素逐层向下命中光标所在控件，返回由内到外的控件链。
/// 使用缓存请求批量读取子元素属性，避免逐元素跨进程调用导致卡顿。
#[cfg(windows)]
unsafe fn uia_control_chain(
    win_hwnd: HWND,
    win_rect: Rect,
    px: i32,
    py: i32,
) -> Vec<(Rect, String)> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, TreeScope_Children,
        UIA_BoundingRectanglePropertyId, UIA_LocalizedControlTypePropertyId, UIA_NamePropertyId,
    };

    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let Ok(automation) =
        CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
    else {
        return Vec::new();
    };
    let Ok(root) = automation.ElementFromHandle(win_hwnd) else {
        return Vec::new();
    };
    let Ok(cache) = automation.CreateCacheRequest() else {
        return Vec::new();
    };
    for prop in [
        UIA_BoundingRectanglePropertyId,
        UIA_NamePropertyId,
        UIA_LocalizedControlTypePropertyId,
    ] {
        let _ = cache.AddProperty(prop);
    }
    let Ok(cond) = automation.CreateTrueCondition() else {
        return Vec::new();
    };

    let mut chain: Vec<(Rect, String)> = Vec::new();
    let mut cur: IUIAutomationElement = root;
    for _depth in 0..12 {
        let Ok(arr) = cur.FindAllBuildCache(TreeScope_Children, &cond, &cache) else {
            break;
        };
        let Ok(len) = arr.Length() else {
            break;
        };
        let mut next: Option<IUIAutomationElement> = None;
        let mut next_rect = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut next_label = String::new();
        // 限制每层扫描数量，避免超大文档造成明显卡顿
        for i in 0..len.min(400) {
            let Ok(child) = arr.GetElement(i) else {
                continue;
            };
            let Ok(r) = child.CachedBoundingRectangle() else {
                continue;
            };
            let rect = Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            };
            if rect.width() < MIN_CANDIDATE_SIZE
                || rect.height() < MIN_CANDIDATE_SIZE
                || !rect.contains(px, py)
            {
                continue;
            }
            if rect.left < win_rect.left - 2
                || rect.top < win_rect.top - 2
                || rect.right > win_rect.right + 2
                || rect.bottom > win_rect.bottom + 2
            {
                continue;
            }
            // 后出现的子元素通常绘制在更上层，取最后一个匹配项
            let name = child
                .CachedName()
                .map(|b| b.to_string())
                .unwrap_or_default();
            let ctype = child
                .CachedLocalizedControlType()
                .map(|b| b.to_string())
                .unwrap_or_default();
            next = Some(child);
            next_rect = rect;
            next_label = control_label(&name, &ctype);
        }
        let Some(child) = next else {
            break;
        };
        if !next_rect.approx_eq(win_rect) {
            chain.push((next_rect, next_label));
            if chain.len() >= 5 {
                break;
            }
        }
        cur = child;
    }
    chain.reverse();
    chain
}

#[cfg(not(windows))]
pub fn pick_candidates_at(
    _px: i32,
    _py: i32,
    _mon_x: i32,
    _mon_y: i32,
    _mon_w: i32,
    _mon_h: i32,
    _exclude_procs: &[String],
) -> Option<PickResult> {
    None
}

#[cfg(not(windows))]
pub fn pick_controls_at(
    _px: i32,
    _py: i32,
    _hwnd: i64,
    _content_hwnd: i64,
    _mon_x: i32,
    _mon_y: i32,
    _mon_w: i32,
    _mon_h: i32,
) -> Vec<PickCandidate> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn block_controls(_hwnd: i64) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excluded_proc_matches_case_insensitive_and_ext() {
        let ex = vec!["Chrome.exe".to_string(), " code ".to_string(), "".to_string()];
        assert!(is_excluded_proc("chrome.exe", &ex));
        assert!(is_excluded_proc("CHROME", &ex));
        assert!(is_excluded_proc("Code.exe", &ex));
        assert!(!is_excluded_proc("notepad.exe", &ex));
        assert!(!is_excluded_proc("", &ex));
    }

    #[test]
    fn rect_helpers() {
        let mon = Rect {
            left: -100,
            top: 0,
            right: 100,
            bottom: 100,
        };
        let r = Rect {
            left: -150,
            top: 10,
            right: 50,
            bottom: 200,
        };
        let c = r.intersect(mon).unwrap();
        assert_eq!((c.left, c.top, c.right, c.bottom), (-100, 10, 50, 100));
        assert!(c.contains(0, 50));
        assert!(!c.contains(100, 50));
        assert!(Rect {
            left: 0,
            top: 0,
            right: 10,
            bottom: 10
        }
        .approx_eq(Rect {
            left: 1,
            top: 1,
            right: 11,
            bottom: 9
        }));
    }

    #[test]
    fn fullscreen_requires_covering_monitor_not_large_area() {
        let mon = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        // 大窗口（约 85% 面积）不应被当成全屏
        let big = Rect {
            left: 100,
            top: 60,
            right: 1800,
            bottom: 1020,
        };
        assert!(!covers_monitor(big, mon));
        // 视觉边界覆盖整个显示器才是无边框全屏
        assert!(covers_monitor(mon, mon));
        let over = Rect {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert!(covers_monitor(over, mon));
        // 贴边但未覆盖右侧
        let partial = Rect {
            left: 0,
            top: 0,
            right: 1900,
            bottom: 1080,
        };
        assert!(!covers_monitor(partial, mon));
    }

    #[test]
    fn control_label_prefers_name_and_type() {
        assert_eq!(control_label(" 发送 ", "按钮"), "发送（按钮）");
        assert_eq!(control_label("", "按钮"), "按钮");
        assert_eq!(control_label("搜索", ""), "搜索");
        assert_eq!(control_label("", ""), "控件");
    }

    #[test]
    fn web_content_label_matches_known_classes() {
        assert_eq!(web_content_label("Chrome_RenderWidgetHostHWND").as_deref(), Some("页面内容"));
        assert_eq!(web_content_label("NotAWebClass"), None);
    }

    #[test]
    fn builder_clips_dedupes_and_requires_point() {
        let mon = Rect {
            left: 0,
            top: 0,
            right: 1000,
            bottom: 800,
        };
        let win = Rect {
            left: -50,
            top: 100,
            right: 600,
            bottom: 500,
        };
        let mut b = CandidateBuilder::new(500, 400, mon, win);
        // 小于最小边长丢弃
        b.add(
            Rect {
                left: 498,
                top: 398,
                right: 503,
                bottom: 403,
            },
            "control",
            "小".into(),
        );
        assert!(b.cands.is_empty());
        // 20px 高的文本框类控件（如 WinForms TextBox）应保留
        b.add(
            Rect {
                left: 450,
                top: 390,
                right: 550,
                bottom: 411,
            },
            "control",
            "输入框".into(),
        );
        assert_eq!(b.cands.len(), 1);
        assert_eq!(b.cands[0].height, 21);
        b.cands.clear();
        // 不含光标丢弃
        b.add(
            Rect {
                left: 0,
                top: 0,
                right: 100,
                bottom: 100,
            },
            "window",
            "窗口".into(),
        );
        assert!(b.cands.is_empty());
        // 裁剪到显示器与窗口范围并保留
        b.add(win, "content", "内容区".into());
        assert_eq!(b.cands.len(), 1);
        assert_eq!(b.cands[0].x, 0);
        assert_eq!(b.cands[0].width, 600);
        // 相同矩形去重
        b.add(
            Rect {
                left: 0,
                top: 100,
                right: 601,
                bottom: 500,
            },
            "window",
            "窗口".into(),
        );
        assert_eq!(b.cands.len(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn pick_candidates_on_primary_monitor() {
        let monitors = lingo_core::capture::enum_monitors().expect("枚举显示器");
        let m = monitors.iter().find(|m| m.primary).unwrap_or(&monitors[0]);
        let px = m.x + m.width as i32 / 2;
        let py = m.y + m.height as i32 / 2;
        if let Some(res) =
            pick_candidates_at(px, py, m.x, m.y, m.width as i32, m.height as i32, &[])
        {
            assert_ne!(res.hwnd, 0);
            for c in &res.candidates {
                assert!(c.width >= MIN_CANDIDATE_SIZE && c.height >= MIN_CANDIDATE_SIZE);
                assert!(c.x >= m.x && c.y >= m.y);
                assert!(c.x + c.width <= m.x + m.width as i32);
                assert!(c.y + c.height <= m.y + m.height as i32);
                assert!(c.x <= px && px < c.x + c.width);
                assert!(c.y <= py && py < c.y + c.height);
            }
        }
    }
}
