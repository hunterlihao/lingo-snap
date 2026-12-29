//! 屏幕捕获（Windows.Graphics.Capture 优先，GDI BitBlt 兜底）与区域裁剪，坐标为物理像素（需 per-monitor DPI 感知）

use image::RgbImage;
use serde::{Deserialize, Serialize};

/// 显示器信息（物理像素坐标）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: usize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// 按区域裁剪（自动做越界保护）
pub fn crop_region(img: &RgbImage, x: i32, y: i32, w: u32, h: u32) -> Result<RgbImage, String> {
    if w == 0 || h == 0 {
        return Err("框选区域为空".into());
    }
    let iw = img.width() as i64;
    let ih = img.height() as i64;
    let x0 = (x as i64).clamp(0, iw);
    let y0 = (y as i64).clamp(0, ih);
    let x1 = (x as i64 + w as i64).clamp(0, iw);
    let y1 = (y as i64 + h as i64).clamp(0, ih);
    let cw = (x1 - x0).max(0) as u32;
    let ch = (y1 - y0).max(0) as u32;
    if cw == 0 || ch == 0 {
        return Err("框选区域超出屏幕范围".into());
    }
    Ok(image::imageops::crop_imm(img, x0 as u32, y0 as u32, cw, ch).to_image())
}

/// 编码为 PNG
pub fn encode_png(img: &RgbImage) -> Result<Vec<u8>, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut buf, image::ImageFormat::Png)
        .map_err(|e| format!("编码 PNG 失败：{}", e))?;
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_basic() {
        let img = RgbImage::from_pixel(100, 80, image::Rgb([10, 20, 30]));
        let c = crop_region(&img, 10, 10, 50, 40).unwrap();
        assert_eq!(c.dimensions(), (50, 40));
    }

    #[test]
    fn crop_clamps_out_of_bounds() {
        let img = RgbImage::from_pixel(100, 80, image::Rgb([0, 0, 0]));
        let c = crop_region(&img, 90, 70, 50, 40).unwrap();
        assert_eq!(c.dimensions(), (10, 10));
        assert!(crop_region(&img, 200, 200, 10, 10).is_err());
        assert!(crop_region(&img, 0, 0, 0, 10).is_err());
    }

    #[test]
    fn png_roundtrip() {
        let img = RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3]));
        let png = encode_png(&img).unwrap();
        assert_eq!(&png[..4], &[0x89, b'P', b'N', b'G']);
    }
}

#[cfg(windows)]
mod imp {
    use super::MonitorInfo;
    use image::RgbImage;
    use std::sync::mpsc;
    use std::time::Duration;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, EnumDisplayMonitors,
        GetDC, GetDIBits, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, DIB_RGB_COLORS, HDC, HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW,
        MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
    use windows_capture::frame::Frame;
    use windows_capture::graphics_capture_api::InternalCaptureControl;
    use windows_capture::monitor::Monitor as WgcMonitor;
    use windows_capture::settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    };

    /// 主显示器标志位
    const MONITORINFOF_PRIMARY: u32 = 1;

    /// 枚举所有显示器
    pub fn enum_monitors() -> Result<Vec<MonitorInfo>, String> {
        unsafe {
            let mut list: Vec<MonitorInfo> = Vec::new();
            let lparam = LPARAM(&mut list as *mut Vec<MonitorInfo> as isize);
            let ok = EnumDisplayMonitors(None, None, Some(enum_proc), lparam);
            if !ok.as_bool() && list.is_empty() {
                return Err("枚举显示器失败".into());
            }
            for (i, m) in list.iter_mut().enumerate() {
                m.index = i;
            }
            if list.is_empty() {
                return Err("未检测到显示器".into());
            }
            Ok(list)
        }
    }

    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let ok = GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut MONITORINFO);
        if ok.as_bool() {
            let r = info.monitorInfo.rcMonitor;
            let width = (r.right - r.left).max(0) as u32;
            let height = (r.bottom - r.top).max(0) as u32;
            if width > 0 && height > 0 {
                list.push(MonitorInfo {
                    index: 0,
                    x: r.left,
                    y: r.top,
                    width,
                    height,
                    primary: (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
                });
            }
        }
        BOOL::from(true)
    }

    /// 抓取指定显示器整屏图像（GDI BitBlt 兜底方案）
    fn capture_monitor_gdi(m: &MonitorInfo) -> Result<RgbImage, String> {
        if m.width == 0 || m.height == 0 {
            return Err("显示器尺寸为空".into());
        }
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return Err("获取屏幕设备上下文失败".into());
            }
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                ReleaseDC(None, screen_dc);
                return Err("创建内存设备上下文失败".into());
            }
            let bmp = CreateCompatibleBitmap(screen_dc, m.width as i32, m.height as i32);
            if bmp.0.is_null() {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return Err("创建位图失败".into());
            }
            let old = SelectObject(mem_dc, HGDIOBJ(bmp.0));
            let blt = BitBlt(
                mem_dc,
                0,
                0,
                m.width as i32,
                m.height as i32,
                Some(screen_dc),
                m.x,
                m.y,
                SRCCOPY,
            );
            if let Err(e) = blt {
                SelectObject(mem_dc, old);
                let _ = DeleteObject(HGDIOBJ(bmp.0));
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return Err(format!("截屏失败：{}", e.message()));
            }

            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: m.width as i32,
                biHeight: -(m.height as i32), // 负高度表示自上而下
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0, // BI_RGB
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let mut buf = vec![0u8; (m.width as usize) * (m.height as usize) * 4];
            let lines = GetDIBits(
                mem_dc,
                bmp,
                0,
                m.height,
                Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            SelectObject(mem_dc, old);
            let _ = DeleteObject(HGDIOBJ(bmp.0));
            let _ = DeleteDC(mem_dc);
            ReleaseDC(None, screen_dc);
            if lines == 0 {
                return Err("读取位图数据失败".into());
            }
            // BGRA -> RGB
            let mut img = RgbImage::new(m.width, m.height);
            for (i, px) in buf.chunks_exact(4).enumerate() {
                let x = (i as u32) % m.width;
                let y = (i as u32) / m.width;
                img.put_pixel(x, y, image::Rgb([px[2], px[1], px[0]]));
            }
            Ok(img)
        }
    }

    /// WGC 单帧捕获处理器：收到一帧有效画面后通过通道回传
    struct ShotHandler {
        tx: mpsc::Sender<RgbImage>,
        sent: bool,
    }

    impl GraphicsCaptureApiHandler for ShotHandler {
        type Flags = mpsc::Sender<RgbImage>;
        type Error = String;

        fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
            Ok(Self {
                tx: ctx.flags,
                sent: false,
            })
        }

        fn on_frame_arrived(
            &mut self,
            frame: &mut Frame<'_>,
            _capture_control: InternalCaptureControl,
        ) -> Result<(), Self::Error> {
            if self.sent {
                return Ok(());
            }
            let buf = frame.buffer().map_err(|e| format!("读取捕获帧失败：{}", e))?;
            let w = buf.width();
            let h = buf.height();
            let mut raw = Vec::new();
            let data = buf.as_nopadding_buffer(&mut raw);
            if w == 0 || h == 0 || data.is_empty() {
                return Ok(());
            }
            // 捕获会话刚建立时驱动偶尔先给全黑帧，跳过等待下一帧
            if data.iter().all(|&b| b == 0) {
                return Ok(());
            }
            let mut img = RgbImage::new(w, h);
            // 请求的格式为 Bgra8，逐像素转成 RGB
            for (dst, px) in img.pixels_mut().zip(data.chunks_exact(4)) {
                *dst = image::Rgb([px[2], px[1], px[0]]);
            }
            if self.tx.send(img).is_ok() {
                self.sent = true;
            }
            Ok(())
        }
    }

    /// 使用 Windows.Graphics.Capture 抓取指定显示器单帧画面
    fn capture_monitor_wgc(m: &MonitorInfo) -> Result<RgbImage, String> {
        let center = POINT {
            x: m.x + (m.width as i32) / 2,
            y: m.y + (m.height as i32) / 2,
        };
        let hmon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
        if hmon.is_invalid() {
            return Err("未找到对应显示器".into());
        }
        let monitor = WgcMonitor::from_raw_hmonitor(hmon.0);
        let (tx, rx) = mpsc::channel::<RgbImage>();
        let settings = Settings::new(
            monitor,
            CursorCaptureSettings::WithoutCursor,
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            tx,
        );
        let control = <ShotHandler as GraphicsCaptureApiHandler>::start_free_threaded(settings)
            .map_err(|e| format!("启动 WGC 捕获失败：{}", e))?;
        let frame = rx.recv_timeout(Duration::from_millis(1500));
        let _ = control.stop();
        frame.map_err(|_| "WGC 捕获超时（未收到画面）".to_string())
    }

    /// 抓取指定显示器整屏图像，返回图像与实际使用的捕获方式
    pub fn capture_monitor_info(m: &MonitorInfo) -> Result<(RgbImage, &'static str), String> {
        if m.width == 0 || m.height == 0 {
            return Err("显示器尺寸为空".into());
        }
        match capture_monitor_wgc(m) {
            Ok(img) => Ok((img, "WGC")),
            Err(wgc_err) => capture_monitor_gdi(m)
                .map(|img| (img, "GDI"))
                .map_err(|gdi_err| format!("{}；GDI 回退也失败：{}", wgc_err, gdi_err)),
        }
    }

    /// 抓取指定显示器整屏图像
    pub fn capture_monitor(m: &MonitorInfo) -> Result<RgbImage, String> {
        capture_monitor_info(m).map(|(img, _)| img)
    }

    #[cfg(test)]
    mod wgc_tests {
        use super::*;

        #[test]
        #[ignore]
        fn wgc_capture_primary_monitor() {
            let monitors = enum_monitors().expect("枚举显示器");
            let m = monitors.iter().find(|m| m.primary).unwrap_or(&monitors[0]);
            let img = capture_monitor_wgc(m).expect("WGC 捕获");
            assert!(img.width() > 0 && img.height() > 0);
            assert!(img.as_raw().iter().any(|&b| b != 0), "画面不应全黑");
        }
    }
}

#[cfg(windows)]
pub use imp::{capture_monitor, capture_monitor_info, enum_monitors};

#[cfg(not(windows))]
pub fn enum_monitors() -> Result<Vec<MonitorInfo>, String> {
    Err("当前平台不支持屏幕捕获".into())
}

#[cfg(not(windows))]
pub fn capture_monitor(_m: &MonitorInfo) -> Result<RgbImage, String> {
    Err("当前平台不支持屏幕捕获".into())
}

#[cfg(not(windows))]
pub fn capture_monitor_info(_m: &MonitorInfo) -> Result<(RgbImage, &'static str), String> {
    Err("当前平台不支持屏幕捕获".into())
}
