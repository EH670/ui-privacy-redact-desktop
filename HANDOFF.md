# Developer Handoff — `ui-privacy-redact-desktop` (Tauri v2 + Rust `ort`)

## 1. Project Context & Repo Split
- **Upstream ML/SDK repo**: `https://github.com/EH670/ui-privacy-redact` (local sibling path: `C:\Users\HHH668\.gemini\antigravity\scratch\ui-privacy-redact`, latest release `v0.7.0-beta`).
- **This repo**: Standalone lightweight desktop system-tray application built with **Tauri v2 (Rust backend + lightweight web frontend)**.
- **Decoupling contract**: Do NOT commit `.onnx` weights into git. Download & SHA-256 verify models listed in `models-manifest.json` on first launch into `%LOCALAPPDATA%\ui-privacy-redact-desktop\models\` (and during local dev, optionally allow importing or copying from `../ui-privacy-redact/models/ui_privacy_v6_s.onnx`).

## 2. Local Machine Environment Snapshot (Windows)
Already installed & verified:
- **Node.js**: `v24.14.1` / **npm**: `11.11.0`
- **Visual Studio 2022 Community** with **MSVC C++ Build Tools** (`Microsoft.VisualStudio.Component.VC.Tools.x86.x64`)
- **WebView2 Runtime**: `158.0.4370.61`
- **winget**: available
- **GitHub CLI (`gh`)**: logged in as `EH670` (NOTE: this repo's `.git/config` uses `gh auth git-credential` so git push authenticates as `EH670` instead of the global Windows Credential Manager account).

Missing (install first in Step 1):
- **Rust (`rustup` / `cargo` / `rustc`)**:
  ```powershell
  winget install -e --id Rustlang.Rustup --accept-package-agreements --accept-source-agreements
  ```
  (After install, ensure `$env:USERPROFILE\.cargo\bin` is in `PATH` and run `rustup default stable-x86_64-pc-windows-msvc`.)

## 3. Exact ONNX Inference Specification (Must Match Upstream `sdk/detector.py`)
Reference implementations live in sibling repo:
- `../ui-privacy-redact/sdk/detector.py` (preprocess, NMS, strip merger, blur/mosaic/solid, padding)
- `../ui-privacy-redact/sdk/clipboard.py` (Win32 native `PNG`/`CF_DIB` read & write avoiding `CF_HDROP` shadowing)
- `../ui-privacy-redact/sdk/watch.py` (loop guard, zero-detection passthrough, pause/resume, restore original)
- `../ui-privacy-redact/web/app.js` (interactive canvas click-toggle + drag-to-add manual masks)

Exact model I/O contract (`ui_privacy_v6_s.onnx` & `ui_privacy_v6_n.onnx`):
1. **Input**:
   - Name: `images` (inspect dynamically from session inputs)
   - Shape: `[1, 3, 960, 960]`, `float32`, RGB in `[0.0, 1.0]`, NCHW
   - **Letterbox**:
     - `scale = min(960 / orig_w, 960 / orig_h)`
     - `nw = round(orig_w * scale)`, `nh = round(orig_h * scale)`
     - `pad_w = (960 - nw) / 2.0`, `pad_h = (960 - nh) / 2.0`
     - Fill canvas with RGB `(114, 114, 114)` and paste bilinearly resized image at `(round(pad_w - 0.1), round(pad_h - 0.1))`.
2. **Output**:
   - Standard Ultralytics YOLO11 layout: `[1, 8, 18900]` (`4 bbox [cx, cy, bw, bh]` + `4 class scores`), transposed to `18900 x 8`.
   - Also support optional `[1, N, 6]` (`[x1, y1, x2, y2, score, cls]`) if an end-to-end NMS model is loaded.
   - **Class IDs**: `0=chat_sidebar`, `1=contact_list`, `2=project_tree`, `3=browser_tabs`.
3. **Post-processing**:
   - Class-agnostic NMS with `iou_thresh = 0.45`, default `conf_thresh = 0.50` (configurable `0.15..0.90`).
   - Map box back to original image pixels: `(coord - pad) / scale`, clamped to `[0, orig_w]` / `[0, orig_h]`.
   - **Horizontal tab strip merger** (`merge_horizontal_tab_strips`): for `browser_tabs` boxes where `h <= 130` and `w >= h * 2.5`, merge adjacent strips when `y_overlap / min(h1, h2) >= 0.45` and `x_gap <= 120`.
   - **Redaction padding**: expand each redacted box outward by `pad` px (default `4` px, clamped to image bounds) before applying Gaussian blur / pixel mosaic / solid fill.

## 4. Windows Clipboard & UX Requirements
1. **Event-driven listener**: Use Win32 `AddClipboardFormatListener` on a hidden message-only window (`HWND_MESSAGE`) — zero polling overhead.
2. **Native bitmap read**: Directly inspect `RegisterClipboardFormatW("PNG")` and `CF_DIB` via `GetClipboardData` (with retry backoff for transient clipboard locks) so third-party tools that also place `CF_HDROP` never shadow the bitmap, while copying ordinary files in Explorer is ignored.
3. **Dual-format write**: Write both `CF_DIB` (BMP minus 14-byte `BITMAPFILEHEADER`) and `PNG` in one `OpenClipboard` / `EmptyClipboard` transaction.
4. **Double loop-prevention guard**:
   - Record post-write `GetClipboardSequenceNumber()`, AND
   - Maintain a bounded ring buffer (e.g. 32 entries) of `blake2b` / `sha256` content hashes of both seen inputs and written redacted outputs.
5. **Non-destructive defaults**:
   - Never touch pre-existing clipboard content at startup.
   - Skip images smaller than `min_size` (default `120 px`).
   - If `detections.is_empty()`, leave the clipboard completely untouched.
6. **Global hotkeys** (avoiding VS Code / browser shortcuts):
   - `Ctrl+Alt+Shift+P`: Pause / Resume auto-redaction (images copied while paused must NOT be retroactively redacted on resume).
   - `Ctrl+Alt+Shift+Z`: Restore the last unredacted original screenshot to clipboard (hash-marked so it does not re-trigger redaction).
   - Optional hotkey to open the quick editor window on the last captured screenshot.

## 5. Recommended Implementation Milestones
1. **M1 — Toolchain & Tauri v2 Scaffold**: Install Rust (`rustup`), scaffold Tauri v2 + Vite/vanilla TS app, verify `cargo tauri dev` builds cleanly with MSVC.
2. **M2 — Rust ONNX Engine (`ort`)**: Implement letterbox, `ort` inference (CPU + optional DirectML EP), NMS, strip merger, blur/mosaic/solid + padding, and verify parity against sibling `../ui-privacy-redact/models/ui_privacy_v6_s.onnx` & `../ui-privacy-redact/web/samples/*.png` via Rust unit tests.
3. **M3 — Win32 Event Clipboard + Tray + Hotkeys**: Implement `AddClipboardFormatListener` watcher, anti-loop guard, restore-original buffer, Tauri system tray menu, native toast notification, and first-run model downloader with SHA-256 verification.
4. **M4 — Settings & Quick Edit Window**: Build clean settings UI (mode, strength, pad, conf, category toggles, model switcher, autostart) + quick interactive canvas editor (click toggle / drag manual box / write back to clipboard).
5. **M5 — Packaging & CI**: Configure GitHub Actions (`windows-latest`) to build & attach `.msi` / NSIS `.exe` installers on tagged releases.
