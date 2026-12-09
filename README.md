# ui-privacy-redact-desktop

Lightweight, 100% offline **system-tray desktop app** built with **Tauri v2 (Rust + ONNX Runtime)** for automatic screenshot privacy redaction on Windows (and macOS).

Powered by ONNX models from [EH670/ui-privacy-redact](https://github.com/EH670/ui-privacy-redact).

## Planned Features
- **Zero-polling clipboard auto-redaction**: Native Win32 `AddClipboardFormatListener` captures new screenshots from any tool (Win+Shift+S, QQ/WeChat, Snipaste, PixPin, ShareX), runs local ONNX inference (`~15–90 ms`), and writes the redacted `CF_DIB` + `PNG` image back seamlessly.
- **Anti-loop & safety net**: Content-hash + sequence loop guard, zero-detection passthrough (clean screenshots untouched), `Ctrl+Alt+Shift+P` pause/resume, and `Ctrl+Alt+Shift+Z` one-key restore of the last unredacted original.
- **System tray & native notifications**: Tray menu for mode (`blur` / `mosaic` / `solid`), strength, padding, per-category toggles (`chat_sidebar`, `contact_list`, `project_tree`, `browser_tabs`), autostart, and model selection (`v6_s` / `v6_n` downloaded & SHA-256 verified on demand from upstream GitHub Releases).
- **Quick interactive editor popup**: Re-open the last screenshot in a lightweight window to click-toggle detected boxes or drag-draw manual masks before copying back to clipboard.

## Architecture
- **Upstream ML & SDK repo**: https://github.com/EH670/ui-privacy-redact
- **Model manifest**: [models-manifest.json](models-manifest.json)
- **Developer handoff & spec**: [HANDOFF.md](HANDOFF.md)

## License
[MIT](LICENSE)
