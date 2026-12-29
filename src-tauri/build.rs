// 嵌入应用清单（管理员权限、长路径、PerMonitorV2 DPI）与图标
fn main() {
    let windows = tauri_build::WindowsAttributes::new()
        .app_manifest(include_str!("app.manifest"))
        .window_icon_path("icons/icon.ico");
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("运行 tauri-build 失败");
    println!("cargo:rerun-if-changed=app.manifest");
}
