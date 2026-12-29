//! 系统“另存为 / 打开”对话框

/// 弹出系统“打开文件”对话框，返回用户选择的完整路径；用户取消返回 Ok(None)
#[cfg(windows)]
pub fn pick_open_path(
    title: &str,
    filter_name: &str,
    ext: &str,
) -> Result<Option<String>, String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    let mut file_buf: Vec<u16> = vec![0u16; 1024];

    // 过滤器格式：显示名\0匹配\0显示名\0匹配\0\0
    let filter_str = format!(
        "{} (*.{})\0*.{}\0所有文件 (*.*)\0*.*\0\0",
        filter_name, ext, ext
    );
    let filter: Vec<u16> = filter_str.encode_utf16().collect();
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok.as_bool() {
        let len = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        if len == 0 {
            return Ok(None);
        }
        Ok(Some(String::from_utf16_lossy(&file_buf[..len])))
    } else {
        Ok(None)
    }
}

#[cfg(not(windows))]
pub fn pick_open_path(
    _title: &str,
    _filter_name: &str,
    _ext: &str,
) -> Result<Option<String>, String> {
    Err("当前系统不支持打开文件对话框".into())
}

/// 弹出系统“另存为”对话框，返回用户选择的完整路径；用户取消返回 Ok(None)
#[cfg(windows)]
pub fn pick_save_path(
    default_name: &str,
    title: &str,
    filter_name: &str,
    ext: &str,
) -> Result<Option<String>, String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    let mut file_buf: Vec<u16> = default_name.encode_utf16().collect();
    file_buf.resize(1024, 0);

    // 过滤器格式：显示名\0匹配\0显示名\0匹配\0\0
    let filter_str = format!(
        "{} (*.{})\0*.{}\0所有文件 (*.*)\0*.*\0\0",
        filter_name, ext, ext
    );
    let filter: Vec<u16> = filter_str.encode_utf16().collect();
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let ext_w: Vec<u16> = ext.encode_utf16().chain(std::iter::once(0)).collect();

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        nFilterIndex: 1,
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        lpstrDefExt: PCWSTR(ext_w.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok.as_bool() {
        let len = file_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(file_buf.len());
        if len == 0 {
            return Ok(None);
        }
        Ok(Some(String::from_utf16_lossy(&file_buf[..len])))
    } else {
        Ok(None)
    }
}

#[cfg(not(windows))]
pub fn pick_save_path(
    _default_name: &str,
    _title: &str,
    _filter_name: &str,
    _ext: &str,
) -> Result<Option<String>, String> {
    Err("当前系统不支持保存对话框".into())
}
