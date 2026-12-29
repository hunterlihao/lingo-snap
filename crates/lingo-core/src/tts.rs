//! 系统语音朗读（Windows SAPI ISpVoice），单后台线程串行处理朗读/停止，支持语速与音色

use std::sync::mpsc;
use std::sync::OnceLock;

enum Cmd {
    Speak { text: String, rate: i32, voice: String },
    Stop,
}

struct Tts {
    tx: mpsc::Sender<Cmd>,
}

static TTS: OnceLock<Result<Tts, String>> = OnceLock::new();

/// 朗读一段文本（会打断上一段朗读）；rate 范围 -10~10，voice 为空表示系统默认
pub fn speak(text: &str, rate: i32, voice: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("没有可朗读的内容".into());
    }
    let tts = TTS.get_or_init(init);
    match tts {
        Ok(t) => t
            .tx
            .send(Cmd::Speak {
                text: text.to_string(),
                rate: rate.clamp(-10, 10),
                voice: voice.trim().to_string(),
            })
            .map_err(|_| "语音线程已退出".to_string()),
        Err(e) => Err(e.clone()),
    }
}

/// 停止当前朗读
pub fn stop() -> Result<(), String> {
    let tts = TTS.get_or_init(init);
    match tts {
        Ok(t) => t
            .tx
            .send(Cmd::Stop)
            .map_err(|_| "语音线程已退出".to_string()),
        Err(e) => Err(e.clone()),
    }
}

/// 列出系统可用的朗读音色（SAPI 语音描述）
pub fn list_voices() -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("lingo-tts-list".into())
            .spawn(imp::list_voices)
            .map_err(|e| format!("启动语音枚举线程失败：{}", e))?
            .join()
            .map_err(|_| "语音枚举线程异常退出".to_string())?
    }
    #[cfg(not(windows))]
    {
        Err("当前系统不支持语音朗读".into())
    }
}

fn init() -> Result<Tts, String> {
    let (tx, rx) = mpsc::channel::<Cmd>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    std::thread::Builder::new()
        .name("lingo-tts".into())
        .spawn(move || run_worker(rx, ready_tx))
        .map_err(|e| format!("启动语音线程失败：{}", e))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(Tts { tx }),
        Ok(Err(e)) => Err(e),
        Err(_) => Err("语音线程启动失败".into()),
    }
}

#[cfg(windows)]
fn run_worker(rx: mpsc::Receiver<Cmd>, ready_tx: mpsc::Sender<Result<(), String>>) {
    use windows::core::PCWSTR;
    use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SVSFlagsAsync, SVSFPurgeBeforeSpeak};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if hr.is_err() {
            let _ = ready_tx.send(Err(format!("初始化语音组件失败：{}", hr.message())));
            return;
        }
        let voice: ISpVoice = match CoCreateInstance(&SpVoice, None, CLSCTX_ALL) {
            Ok(v) => v,
            Err(e) => {
                let _ = ready_tx.send(Err(format!("创建语音引擎失败：{}", e)));
                return;
            }
        };
        let _ = ready_tx.send(Ok(()));
        // 当前已应用的音色名称，避免每句都重新查找 token
        let mut current_voice: Option<String> = None;
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Speak { text, rate, voice: want } => {
                    let _ = voice.SetRate(rate);
                    if want.is_empty() {
                        current_voice = None;
                    } else if current_voice.as_deref() != Some(want.as_str()) {
                        match imp::find_voice_token(&want) {
                            Some(token) => {
                                if voice.SetVoice(&token).is_ok() {
                                    current_voice = Some(want);
                                }
                            }
                            None => {
                                current_voice = None;
                            }
                        }
                    }
                    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
                    let _ = voice.Speak(
                        PCWSTR(wide.as_ptr()),
                        SVSFlagsAsync.0 as u32,
                        None,
                    );
                }
                Cmd::Stop => {
                    let _ = voice.Speak(
                        PCWSTR::null(),
                        (SVSFlagsAsync.0 | SVSFPurgeBeforeSpeak.0) as u32,
                        None,
                    );
                }
            }
        }
    }
}

#[cfg(not(windows))]
fn run_worker(_rx: mpsc::Receiver<Cmd>, ready_tx: mpsc::Sender<Result<(), String>>) {
    let _ = ready_tx.send(Err("当前系统不支持语音朗读".into()));
}

#[cfg(windows)]
mod imp {
    use windows::core::{w, PCWSTR, PWSTR};
    use windows::Win32::Media::Speech::{
        IEnumSpObjectTokens, ISpObjectToken, ISpObjectTokenCategory, SpObjectTokenCategory,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

    /// 枚举桌面 SAPI 语音（HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices）
    unsafe fn enum_voices() -> windows::core::Result<IEnumSpObjectTokens> {
        let category: ISpObjectTokenCategory =
            CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        let cat_id: Vec<u16> = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        category.SetId(PCWSTR(cat_id.as_ptr()), false)?;
        category.EnumTokens(PCWSTR::null(), PCWSTR::null())
    }

    unsafe fn take_pwstr(p: PWSTR) -> String {
        if p.is_null() {
            return String::new();
        }
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        s
    }

    /// 读取语音描述：优先 token 默认值，其次 Attributes\Name，最后回退 token id
    unsafe fn describe(token: &ISpObjectToken) -> Option<String> {
        if let Ok(p) = token.GetStringValue(PCWSTR::null()) {
            let s = take_pwstr(p);
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
        if let Ok(attrs) = token.OpenKey(w!("Attributes")) {
            if let Ok(p) = attrs.GetStringValue(w!("Name")) {
                let s = take_pwstr(p);
                if !s.trim().is_empty() {
                    return Some(s);
                }
            }
        }
        if let Ok(id) = token.GetId() {
            let s = take_pwstr(id);
            if !s.trim().is_empty() {
                return Some(s);
            }
        }
        None
    }

    pub fn find_voice_token(name: &str) -> Option<ISpObjectToken> {
        unsafe {
            let list = enum_voices().ok()?;
            let mut item: Option<ISpObjectToken> = None;
            while list.Next(1, &mut item, None).is_ok() {
                let Some(token) = item.take() else {
                    break;
                };
                if let Some(desc) = describe(&token) {
                    if desc == name || desc.trim() == name.trim() {
                        return Some(token);
                    }
                }
            }
            None
        }
    }

    pub fn list_voices() -> Result<Vec<String>, String> {
        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            // RPC_E_CHANGED_MODE 等“已初始化”情况仍可继续使用 COM
            let _ = hr;
            let list = enum_voices().map_err(|e| format!("枚举语音失败：{}", e))?;
            let mut out: Vec<String> = Vec::new();
            let mut item: Option<ISpObjectToken> = None;
            while list.Next(1, &mut item, None).is_ok() {
                let Some(token) = item.take() else {
                    break;
                };
                if let Some(desc) = describe(&token) {
                    let desc = desc.trim().to_string();
                    if !desc.is_empty() && !out.contains(&desc) {
                        out.push(desc);
                    }
                }
            }
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "需要音频设备，手动运行验证 SAPI 可用"]
    fn speak_and_stop_no_panic() {
        assert!(super::speak("LingoSnap 语音测试", 0, "").is_ok());
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(super::stop().is_ok());
    }

    #[test]
    fn list_voices_no_panic() {
        let _ = super::list_voices();
    }
}
