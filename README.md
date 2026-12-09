# ui-privacy-redact-desktop

Pure-Rust, zero-frontend, 100% offline **Windows system-tray utility** for automatic screenshot privacy redaction (`ort` ONNX Runtime memory-mapped INT8 CPU + native Win32 clipboard listener).

Powered by ONNX models from [EH670/ui-privacy-redact](https://github.com/EH670/ui-privacy-redact) · [Download Windows x64 Portable Release](https://github.com/EH670/ui-privacy-redact-desktop/releases/latest)

![Before and After Preview](assets/preview.png)

## Features
- **Zero WebView / Ultra-Low Memory**:
  - Single native Rust binary with adaptive dark/light Windows system-tray wireframe icon.
  - **Standby RAM**: ~0.6 MB Private WS / ~3.1 MB Commit (lazy startup + automatic 3-minute idle unload + working-set trim).
  - **Inference Peak RAM**: **~85.5 MB PeakCommit on 4K `3840×2160`** powered by a zero-copy `v6_s_int8` (12.0 MB) + `v6_n_int8` (4.3 MB) static `QOperator` INT8 union ensemble with memory-mapped `.ort` caches, arena-free CPU EP, and decoupled in-place redaction (`24/25` on 1080p & 4K HiDPI with `18/18` full recall).
- **Zero-polling Win32 clipboard auto-redaction**: `AddClipboardFormatListener` on hidden top-level tool window; directly reads `PNG` / `CF_DIB` / `CF_DIBV5` (bypassing `CF_HDROP` shadowing, zero-reencode raw PNG reuse + direct `GlobalAlloc` `CF_DIB`), runs local ONNX inference, and writes dual-format `CF_DIB` + `PNG` back seamlessly.
- **Anti-loop & privacy safety net**:
  - Sequence number + 32-entry SHA-256 content-hash ring buffer
  - Zero-detection passthrough (clean screenshots untouched) & startup sequence priming
  - `Ctrl+Z` (default, pass-through `WH_KEYBOARD_LL`) — Toggle last screenshot between unredacted original (1st press) and redacted version (2nd press) while the screenshot is active on the clipboard, without swallowing normal Undo in other apps
  - Automatic `Win+V` clipboard history & cloud sync exclusion when restoring unredacted originals (`CanIncludeInClipboardHistory=0`, `CanUploadClipboardDataToCloud=0`)
  - Optional zero-focus click-through native Win32 bottom-right toast pill (adaptive dark/light, auto-hides after 1.8 s)
  - `Ctrl+Alt+Shift+P` — Pause / Resume auto-redaction (images copied while paused are not retroactively redacted)
- **Clean Native Tray Menu (Auto OS Language: 简体中文 / 繁體中文 / English / 日本語 / 한국어)**:
  - Automatically matches Windows UI language via `GetUserDefaultUILanguage` (overrideable via `language` in `config.json` or `UI_PRIVACY_LANG`)
  - Live status & count, Undo/Reapply, Pause/Resume
  - **Style** (Blur / Mosaic / Solid + Light / Medium / Heavy strength)
  - **Regions** (Chat Sidebar / Contact List / Project Tree / Browser Tabs; optional per-class `class_thresholds` in `config.json`)
  - **Hotkeys...** (minimal native Win32 hotkey recorder dialog with conflict detection & live reload)
  - **Settings** (Sensitivity, Toast Notice, Sound, Idle Sleep, Skip Win+V History, Launch at Startup, Open Data Folder)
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
