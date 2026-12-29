//! 划词取词：模拟 Ctrl+C 读取剪贴板；以及剪贴板写入

use std::time::{Duration, Instant};

/// 读取当前选中的文本（模拟 Ctrl+C，通过剪贴板序号变化判断复制完成，不清空剪贴板）
pub fn get_selected_text() -> Result<String, String> {
    // 快捷键按下瞬间修饰键（Alt/Ctrl/Shift/Win）通常还没松开，
    // 必须先等它们释放，否则 Ctrl+C 会变成 Ctrl+Alt+C 导致复制失败
    #[cfg(windows)]
    wait_modifiers_released();
    get_selected_text_timeout(800)
}

/// 供免快捷键划词使用：更短的等待时间
pub fn get_selected_text_fast(timeout_ms: u64) -> Result<String, String> {
    get_selected_text_timeout(timeout_ms)
}

#[cfg(windows)]
fn get_selected_text_timeout(timeout_ms: u64) -> Result<String, String> {
    use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败：{}", e))?;
    let seq_before = unsafe { GetClipboardSequenceNumber() };
    send_ctrl_c()?;

    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(timeout_ms) {
        std::thread::sleep(Duration::from_millis(25));
        let seq = unsafe { GetClipboardSequenceNumber() };
        if seq == seq_before {
            continue;
        }
        if let Ok(text) = clipboard.get_text() {
            let t = text.trim().to_string();
            if !t.is_empty() {
                return Ok(t);
            }
        }
    }
    Err("未获取到选中文本，请先选中文字后再按快捷键".into())
}

#[cfg(not(windows))]
fn get_selected_text_timeout(_timeout_ms: u64) -> Result<String, String> {
    Err("仅支持 Windows 取词".into())
}

/// 当前前台窗口是否属于本进程
#[cfg(windows)]
pub fn foreground_is_self() -> bool {
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

/// 当前前台窗口是否属于本进程
#[cfg(not(windows))]
pub fn foreground_is_self() -> bool {
    false
}

/// 写入剪贴板
pub fn copy_text(text: &str) -> Result<(), String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("访问剪贴板失败：{}", e))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|e| format!("写入剪贴板失败：{}", e))
}

#[cfg(windows)]
fn wait_modifiers_released() {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    };
    let keys = [VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN];
    let start = Instant::now();
    loop {
        let any_down = keys
            .iter()
            .any(|k| (unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000) != 0);
        if !any_down || start.elapsed() > Duration::from_millis(500) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(windows)]
fn send_ctrl_c() -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VIRTUAL_KEY, VK_CONTROL, VK_C,
    };

    fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        KEYBD_EVENT_FLAGS(0)
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    let inputs = [
        key_input(VK_CONTROL, false),
        key_input(VK_C, false),
        key_input(VK_C, true),
        key_input(VK_CONTROL, true),
    ];
    unsafe {
        let sent = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        if sent == 0 {
            return Err("模拟按键失败，请确认程序以管理员身份运行".into());
        }
    }
    Ok(())
}
