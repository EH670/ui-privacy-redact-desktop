# ui-privacy-redact-desktop

[![CI](https://github.com/EH670/ui-privacy-redact-desktop/actions/workflows/ci.yml/badge.svg)](https://github.com/EH670/ui-privacy-redact-desktop/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/EH670/ui-privacy-redact-desktop)](https://github.com/EH670/ui-privacy-redact-desktop/releases/latest)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-0078d4)](https://github.com/EH670/ui-privacy-redact-desktop/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)

[English](README.md) | **简体中文**

纯 Rust、零前端（无 WebView）、100% 本地离线的 **Windows 系统托盘截图自动打码工具**（基于 `ort` ONNX Runtime 内存映射 INT8 CPU 推理与原生 Win32 剪贴板事件监听）。

模型与训练流水线来自 [EH670/ui-privacy-redact](https://github.com/EH670/ui-privacy-redact) · [下载 Windows x64 便携版](https://github.com/EH670/ui-privacy-redact-desktop/releases/latest)

![打码前后效果对比](assets/preview.png)

## 安装使用

### 方式一：绿色便携版（推荐）
1. 在 [Latest Release](https://github.com/EH670/ui-privacy-redact-desktop/releases/latest) 下载 `ui-privacy-redact-desktop-windows-x64.zip`。
2. 解压到任意目录（保持 `DirectML.dll` 与 `ui-privacy-redact-desktop.exe` 同目录），双击运行即可驻留托盘。
3. 首次启动会自动下载并 SHA-256 校验双 INT8 ONNX 模型（`12.0 MB` + `4.3 MB`）至 `%LOCALAPPDATA%\ui-privacy-redact-desktop\models\`，之后完全离线运行。

### 方式二：Scoop 安装
```powershell
scoop install https://raw.githubusercontent.com/EH670/ui-privacy-redact-desktop/main/packaging/scoop/ui-privacy-redact-desktop.json
```

> **Windows SmartScreen 提示**：由于开源个人项目当前未购置商业代码签名证书，首次运行可能弹出「Windows 已保护你的电脑」。点击 **更多信息 → 仍要运行** 即可（也可对照 Release 中的 `SHA256SUMS.txt` 校验压缩包哈希，或从源码自行编译）。

## 核心特性
- **零 WebView / 极致低内存**：
  - 单文件原生 Rust 程序，托盘线框图标随 Windows 浅色/深色任务栏自动反色适配。
  - **待机内存**：~`0.6 MB` 私有工作集 / ~`3.1 MB` 提交内存（懒加载 + 3 分钟空闲自动卸载模型 + 工作集回收）。
  - **推理峰值内存**：**4K (`3840×2160`) 仅 ~`85.5 MB` PeakCommit**；采用零拷贝 `v6_s_int8` (`12.0 MB`) + `v6_n_int8` (`4.3 MB`) 静态 `QOperator` INT8 双模型并集集成、`.ort` 内存映射与无 Arena CPU EP。
- **零轮询原生剪贴板自动打码**：
  - 通过 `AddClipboardFormatListener` 事件驱动监听，直读 `PNG` / `CF_DIB` / `CF_DIBV5`（绕开 `CF_HDROP` 截胡），原子双格式写回 `CF_DIB` + `PNG`。
  - **无接缝打码**：支持先读后写 Halo 外扩高斯模糊、全局坐标网格对齐马赛克、纯色遮挡，相邻或重叠检测框交界处彻底零接缝。
  - **打码中 `Ctrl+V` 自动排队补发**：截完图秒按 `Ctrl+V` 时，若后台仍在打码，自动微秒级暂存该次粘贴并在打码写回完成的瞬间自动补发 `Ctrl+V`（纯文本复制零介入、2.5 秒硬超时防卡死、自动检测 UIPI 权限）。
- **防循环与隐私保护**：
  - 剪贴板序列号 + 32 项 SHA-256 内容哈希环形缓存双重防循环；零检出时不改动剪贴板。
  - **`Ctrl+Z` 无侵入二段撤回**：透传低级键盘钩子（不抢占其他软件正常撤销）；连按 1 次还原原图（自动标记跳过 `Win+V` 剪贴板历史与云同步），再按 1 次恢复打码。
  - **`Ctrl+Alt+Shift+P`**：暂停 / 恢复自动打码（暂停期间的截图不会补打码）。
  - 可选右下角零焦点穿透式 Win32 轻提示（自适应浅/深色，1.8 秒自动消失）。
- **极简原生托盘菜单（5 语言自动识别）**：
  - 自动匹配系统界面语言（简体中文 / 繁體中文 / English / 日本語 / 한국어），支持 `config.json` 中 `"language"` 或环境变量 `UI_PRIVACY_LANG` 手动覆盖。
  - 支持打码方式与轻/中/重强度、4 类保护区域（聊天侧栏 / 联系人列表 / 项目文件树 / 浏览器标签栏）、灵敏度预设、原生快捷键录屏配置弹窗。
- **管理员权限免 UAC 自启（任务计划程序）**：
  - 在托盘勾选 **设置 → 管理员权限自启**，自动通过 Windows 任务计划程序注册 `\UIPrivacyRedactDesktop`（`ONLOGON` + `RunLevel=HighestAvailable`，允许电池运行、取消 72 小时超时限制），并清理普通 `HKCU\...\Run` 项防止开机双启。
  - 仅在首次开启时弹 **1 次** UAC 授权，授权后立即以管理员身份无缝接管托盘（顶部状态显示 `运行中 · 管理员`），此后每次开机登录静默提权、**零 UAC 弹窗**。
  - **作用**：绕开 Windows UIPI 权限隔离，即使焦点在管理员终端、任务管理器或提权 IDE 中，`Ctrl+V` 自动排队补发与 `Ctrl+Z` 撤回也能 100% 生效。
  - 关闭方式：取消勾选 **管理员权限自启**（回退普通自启）或关闭 **开机自启**（全部清理）；亦可手动执行 `schtasks /Delete /TN UIPrivacyRedactDesktop /F`。

## 从源码构建

```powershell
# 运行全部单元测试
cargo test -- --nocapture

# 编译 Release 可执行文件 (target\release\ui-privacy-redact-desktop.exe)
cargo build --release
```

## 更新日志与反馈
- 版本变更见 [CHANGELOG.md](CHANGELOG.md)。
- 遇到漏检或误检，欢迎在 [Issues](https://github.com/EH670/ui-privacy-redact-desktop/issues/new/choose) 提交脱敏后的截图样本用于持续优化模型。

## 许可证
[MIT](LICENSE)
