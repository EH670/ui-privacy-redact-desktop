# ui-privacy-redact-desktop

Pure-Rust, zero-frontend, 100% offline **Windows system-tray utility** for automatic screenshot privacy redaction (`ort` ONNX Runtime DirectML/CPU + native Win32 clipboard listener).

Powered by ONNX models from [EH670/ui-privacy-redact](https://github.com/EH670/ui-privacy-redact).

## Features
- **Zero WebView / Zero Frontend**: Single native Rust binary with Windows system tray icon (left-click or right-click opens native context menu).
- **Zero-polling Win32 clipboard auto-redaction**: `AddClipboardFormatListener` on hidden `HWND_MESSAGE` window; directly reads `PNG`/`CF_DIB` (bypassing `CF_HDROP` shadowing), runs local ONNX inference (~20 ms DirectML / ~100 ms CPU), and writes dual-format `CF_DIB` + `PNG` back seamlessly.
- **Anti-loop & safety net**:
  - Sequence number + 32-entry SHA-256 content-hash ring buffer
  - Zero-detection passthrough (clean screenshots untouched) & startup sequence priming
  - `Ctrl+Z` (default, pass-through) — Toggle last screenshot between unredacted original (1st press) and redacted version (2nd press) while the screenshot is active on the clipboard, without swallowing normal Undo in other apps
  - `Ctrl+Alt+Shift+P` — Pause / Resume auto-redaction (images copied while paused are not retroactively redacted)
- **Clean Tray Menu**:
  - Live status & count
  - **撤回上次打码 (恢复原图)** / **暂停或恢复自动打码**
  - **打码方式**（高斯模糊 / 像素马赛克 / 纯色遮挡）
  - **保护区域**（`chat_sidebar` / `contact_list` / `project_tree` / `browser_tabs`）
  - **快捷键设置...**（原生 Win32 录键弹窗，支持自定义/清除/恢复默认/冲突检测/热生效）
  - **更多设置**（强度档位、模型切换 `v6_s`/`v6_n`、DirectML GPU 加速、提示音、开机自启、打开配置目录）
  - **退出**
- **First-run SHA-256 model cache**: Automatically verifies & caches weights from [models-manifest.json](models-manifest.json) into `%LOCALAPPDATA%\ui-privacy-redact-desktop\models\`.

## Build & Run

```powershell
# Run unit tests (includes ONNX parity tests against ../ui-privacy-redact)
cargo test -- --nocapture

# Build standalone release executable (target\release\ui-privacy-redact-desktop.exe)
cargo build --release
```

## License
[MIT](LICENSE)
