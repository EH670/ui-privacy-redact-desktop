# ui-privacy-redact-desktop

Pure-Rust, zero-frontend, 100% offline **Windows system-tray utility** for automatic screenshot privacy redaction (`ort` ONNX Runtime memory-mapped CPU / optional DirectML + native Win32 clipboard listener).

Powered by ONNX models from [EH670/ui-privacy-redact](https://github.com/EH670/ui-privacy-redact).

## Features
- **Zero WebView / Ultra-Low Memory**:
  - Single native Rust binary with adaptive dark/light Windows system-tray wireframe icon.
  - **Standby RAM**: ~0.6 MB Private WS / ~3.1 MB Commit (lazy startup + automatic 3-minute idle unload + working-set trim).
  - **Inference Peak RAM**: **~61 MB (900p) / ~70 MB (4K `3840×2160`) PeakCommit** (`< 86 MB` TotalWS) on default `v6_n_int8` (4.3 MB static `QOperator` INT8 + FP32 Detect head + memory-mapped `.ort` cache + arena-free CPU EP + decoupled in-place redaction). Optional `v6_s_int8` (12.0 MB, ~82 MB 4K peak, 24/25 red-team), FP32 `v6_n`/`v6_s`, and DirectML GPU acceleration available in tray menu.
- **Zero-polling Win32 clipboard auto-redaction**: `AddClipboardFormatListener` on hidden top-level tool window; directly reads `PNG` / `CF_DIB` / `CF_DIBV5` (bypassing `CF_HDROP` shadowing, zero-reencode raw PNG reuse + single-allocation `CF_DIB`), runs local ONNX inference, and writes dual-format `CF_DIB` + `PNG` back seamlessly.
- **Anti-loop & privacy safety net**:
  - Sequence number + 32-entry SHA-256 content-hash ring buffer
  - Zero-detection passthrough (clean screenshots untouched) & startup sequence priming
  - `Ctrl+Z` (default, pass-through `WH_KEYBOARD_LL`) — Toggle last screenshot between unredacted original (1st press) and redacted version (2nd press) while the screenshot is active on the clipboard, without swallowing normal Undo in other apps
  - Automatic `Win+V` clipboard history & cloud sync exclusion when restoring unredacted originals (`CanIncludeInClipboardHistory=0`, `CanUploadClipboardDataToCloud=0`)
  - Optional zero-focus click-through native Win32 bottom-right toast pill (adaptive dark/light, auto-hides after 1.8 s)
  - `Ctrl+Alt+Shift+P` — Pause / Resume auto-redaction (images copied while paused are not retroactively redacted)
- **Clean Native Tray Menu**:
  - Live status & count
  - **撤回上次打码 (恢复原图)** / **暂停或恢复自动打码**
  - **打码方式**（高斯模糊 / 像素马赛克 / 纯色遮挡）
  - **保护区域**（`chat_sidebar` / `contact_list` / `project_tree` / `browser_tabs`，`config.json` 另支持按类别 `class_thresholds` 精细覆盖）
  - **快捷键设置...**（Per-Monitor v2 DPI-aware 原生 Win32 录键弹窗，支持自定义/清除/恢复默认/冲突检测/热生效）
  - **更多设置**（强度档位、灵敏度档位 `0.35`/`0.50`/`0.65`、模型切换 `v6_n`/`v6_s`、DirectML GPU 加速、空闲 3 分钟自动休眠、撤回原图不入 `Win+V` 历史、打码后右下角轻提示、提示音、开机自启、打开配置目录）
  - **退出**
- **First-run SHA-256 model cache**: Automatically verifies & caches weights from [models-manifest.json](models-manifest.json) (plus pre-built `.opt2.ort` mmap cache) into `%LOCALAPPDATA%\ui-privacy-redact-desktop\models\`.

## Build & Run

```powershell
# Run unit tests (includes ONNX + .ort mmap parity tests against ../ui-privacy-redact)
cargo test -- --nocapture

# Build standalone release executable (target\release\ui-privacy-redact-desktop.exe)
cargo build --release
```

## License
[MIT](LICENSE)
