# LingoSnap

> 自配 AI · 划词翻译 · 截图翻译 —— Windows 便携翻译工具（Tauri 2 + Vue 3 + Rust）

## 功能（一期 · 核心完整版）

- **输入翻译**：主窗口输入文本，流式显示译文（Ctrl + Enter 翻译）
- **划词翻译**：全局快捷键 → 自动复制选中文本 → 浮窗流式显示译文
- **截图翻译 / 截图 OCR**：全局快捷键 → 全屏框选 → Windows 系统离线 OCR → 翻译 / 仅识别
  - 框选支持窗口/控件吸附：悬停实时高亮整窗、内容区与 UIA 控件，滚轮/Tab 切换层级，点击即可选中
- **多套 AI 供应商档案**：`OpenAI 兼容（Chat Completions）`、`Anthropic（Messages API）`、`Ollama`
  - 每套可配：名称、BaseURL、API Key、模型、温度、Max Tokens、视觉模型
  - 支持流式输出、自定义系统/用户提示词（`{{text}}` `{{from}}` `{{to}}`）、获取模型列表、连通性测试
  - 开启“视觉模型”后，截图翻译直接把裁剪图发给模型识别并翻译（否则走系统 OCR）
- **全局快捷键**（可改）、**托盘常驻**、**历史记录**（复制/删除/清空）、**单实例**
- 固定浅色主题；便携模式：所有数据落在 exe 同目录，不写注册表 / AppData
- 依赖系统 WebView2 运行时（Win10/11 已内置）

## 数据目录（exe 同目录）

```
lingo-snap.exe
config.json          # 全部配置（含 API Key，请妥善保管）
data/history.json    # 翻译历史（最多 200 条）
cache/shots/         # 截图缓存（下次截图时自动清理）
logs/app.log         # 运行日志
```

> 开发态运行（`npx tauri dev`）时，exe 位于 `src-tauri/target/debug/`，配置同样生成在该目录下。

## 默认快捷键

| 动作 | 默认键 |
|---|---|
| 划词翻译 | `Alt+D` |
| 截图翻译 | `Alt+W` |
| 截图 OCR | `Alt+O` |
| 输入翻译 | `Alt+Q` |

均在「设置 → 全局快捷键」中可改，保存后立即生效；浮窗内 `Esc` 关闭。

## 使用步骤

1. 解压便携包，双击 `lingo-snap.exe`（程序以管理员权限运行，便于向任意窗口发送取词按键）。
2. 打开「设置 → 供应商档案」，填写 BaseURL / API Key / 模型（可点“获取模型”），点“测试连接”确认可用。
3. 「翻译」页输入文本翻译；任意程序选中文字按 `Alt+D` 划词翻译；按 `Alt+W` 框选截图翻译。

## 截图 OCR 说明

- 使用 Windows 系统离线 OCR（`Windows.Media.Ocr`），零额外体积。
- 若「设置 → 通用与截图 → 系统 OCR 语言」为空：进入 Windows 设置 → 时间和语言 → 语言和区域，添加“中文(简体)”或“English”，并在该语言的“语言选项”中安装“光学字符识别(OCR)”。
- 配置了视觉模型的供应商可跳过系统 OCR，直接由视觉模型识别并翻译。

## 构建（开发者）

环境：Node 18+、Rust stable（MSVC 工具链）、WebView2（系统自带）。

```bash
npm install
npm run build
cargo build --release --features custom-protocol --manifest-path src-tauri/Cargo.toml
# 产物：target/release/lingo-snap.exe（workspace 根 target 目录）
```

校验命令：

```bash
cargo test -p lingo-core                  # 核心库单元测试
npx vue-tsc --noEmit                      # 前端类型检查
npm run build                             # 前端构建
cargo check --manifest-path src-tauri/Cargo.toml
```

> 本机若 `cargo` 找不到 `rustc`，构建前把工具链目录前置到 PATH：
> ```powershell
> $env:PATH="$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-msvc\bin;$env:USERPROFILE\.cargo\bin;$env:PATH"
> ```

打包便携包：

```powershell
Compress-Archive -Path "target\release\lingo-snap.exe" -DestinationPath "lingo-snap-portable.zip" -Force
```

## 目录结构

```
lingo-snap/
├─ crates/lingo-core/      # 纯逻辑库：config / history / prompt / ai / ocr / capture / selection
├─ src-tauri/              # Tauri 壳：窗口、全局热键、托盘、自定义协议、命令
├─ src/                    # Vue 3 + Element Plus 前端（主窗口 / 浮窗 / 截图框选）
├─ src-tauri/app.manifest  # requireAdministrator + longPathAware + PerMonitorV2
└─ Cargo.toml              # workspace
```

## 免责

- 非流式/流式翻译均可能受模型服务稳定性影响，接口错误会原样提示。
- `config.json` 含 API Key，请勿随意分享。

## 开源协议

本项目基于 [MIT](LICENSE) 协议开源。
