# Changelog

All notable changes to `ui-privacy-redact-desktop` are documented in this file.

## [v0.2.0] - 2026-12-10

### Added
- **Zero-copy INT8 dual-model union ensemble (`v6_s_int8` + `v6_n_int8`)**: shares a single 10.5 MB letterbox tensor across both `.opt2.ort` memory-mapped sessions for high recall on both narrow IDE sidebars and vertical browser tab strips while keeping 4K (`3840×2160`) peak commit under 90 MB (`~85.5 MB`).
- **Zero-race in-flight `Ctrl+V` paste guard**: defers premature `Ctrl+V` presses while a fresh screenshot is still being redacted and automatically replays paste via `SendInput` the instant the redacted image lands on the clipboard (UIPI-safe, hard 2.5 s safety timeout).
- **UAC-free Administrator autostart**: **Settings → Launch as Admin** registers a Windows Task Scheduler logon task (`\UIPrivacyRedactDesktop`, `ONLOGON` + `HighestAvailable`, battery-safe, `PT0S` execution limit), removes `HKCU\...\Run` to avoid duplicates, and seamlessly takes over as an elevated tray instance after a single UAC confirmation.
- **5-language automatic i18n**: auto-detects Simplified Chinese, Traditional Chinese, English, Japanese, and Korean via `GetUserDefaultUILanguage` (overrideable via `config.json` `"language"` or `UI_PRIVACY_LANG`).
- **Default-on launch at startup**, Scoop manifest (`packaging/scoop/ui-privacy-redact-desktop.json`), bilingual README (`README.md` / `README.zh-CN.md`), and GitHub Issue templates.

### Fixed
- **Seamless redaction across touching/overlapping boxes**: replaced sequential per-box crop/paste with read-before-write halo Blur (`halo = min(3 * strength, 96)`) and globally phase-locked `(x / block, y / block)` Mosaic.
- **Critical-path paste latency**: kept `<= 4.5 MP` images inline across inference, deferred `Ctrl+Z` undo PNG encoding until after clipboard write & paste replay using exact local patch capture/restore, reduced clipboard debounce to `15 ms`, switched PNG encoding to `Fast + NoFilter`, and enabled `opt-level = 3` for `image`/`png`/`flate2`.
- **Clean native Win32 hotkey dialog & decluttered tray menu**: fixed DPI proportions and merged redaction style/strength & sensitivity submenus.

## [v0.1.0] - 2026-12-09

### Added
- Initial pure-Rust, zero-WebView Windows system-tray auto-redactor (`ort` ONNX Runtime memory-mapped CPU inference + `AddClipboardFormatListener`).
- Adaptive dark/light wireframe tray icon, non-activating bottom-right native Win32 toast pill, pass-through `Ctrl+Z` 2-state undo with `Win+V` clipboard history exclusion, 3-minute idle model unload (`~0.6 MB` standby RAM), and SHA-256 verified first-run model download.
