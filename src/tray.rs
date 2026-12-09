use anyhow::{Context, Result};
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::detector::RedactionMode;
use crate::watcher::TraySnapshot;

const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../icons/32x32.png");

fn load_tray_icons() -> Result<(Icon, Icon)> {
    let img = image::load_from_memory(EMBEDDED_ICON_PNG)
        .context("Failed to decode embedded 32x32 tray PNG")?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let active_rgba = img.clone().into_raw();

    // Paused variant: tint transparent white wireframe strokes to warm amber (preserving anti-aliased alpha)
    let mut paused_rgba = active_rgba.clone();
    for px in paused_rgba.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        px[0] = 245;
        px[1] = 180;
        px[2] = 55;
        px[3] = ((px[3] as u16 * 88) / 100) as u8;
    }

    let active = Icon::from_rgba(active_rgba, w, h).context("Failed to build active Icon")?;
    let paused = Icon::from_rgba(paused_rgba, w, h).context("Failed to build paused Icon")?;
    Ok((active, paused))
}

fn category_label(cat: &str) -> &'static str {
    match cat {
        "chat_sidebar" => "AI 对话侧栏 (chat_sidebar)",
        "contact_list" => "聊天联系人 (contact_list)",
        "project_tree" => "IDE 文件树 (project_tree)",
        "browser_tabs" => "浏览器标签栏 (browser_tabs)",
        _ => "未知区域",
    }
}

pub fn format_tooltip(snap: &TraySnapshot) -> String {
    if let Some(dl) = &snap.download_message {
        return format!("UI Privacy Redact — {dl}");
    }
    if let Some(err) = &snap.status_error {
        return format!("UI Privacy Redact — 错误: {err}");
    }
    if !snap.detector_ready {
        return "UI Privacy Redact — 正在加载模型...".to_string();
    }
    if snap.paused {
        return format!(
            "UI Privacy Redact — 已暂停 (本次已打码 {} 张)",
            snap.stats.redacted
        );
    }
    format!(
        "UI Privacy Redact — 监听中 ({} · {} · 已打码 {} 张)",
        snap.active_model_id.as_deref().unwrap_or(""),
        snap.active_provider,
        snap.stats.redacted
    )
}

pub fn build_menu(snap: &TraySnapshot) -> Result<Menu> {
    let status_text = if let Some(dl) = &snap.download_message {
        format!("状态：{dl}")
    } else if let Some(err) = &snap.status_error {
        format!("状态：加载失败 ({err})")
    } else if !snap.detector_ready {
        "状态：正在初始化模型...".to_string()
    } else if snap.paused {
        format!("状态：已暂停 · 已打码 {} 张", snap.stats.redacted)
    } else {
        format!(
            "状态：监听中 ({} · {}) · 已打码 {} 张",
            snap.active_model_id.as_deref().unwrap_or(""),
            snap.active_provider,
            snap.stats.redacted
        )
    };

    let menu = Menu::new();
    let status_item = MenuItem::with_id("status", status_text, false, None);
    let undo_base = if snap.last_showing_original {
        "恢复上次打码 (重新打码)"
    } else {
        "撤回上次打码 (恢复原图)"
    };
    let undo_label = if snap.config.hotkey_undo.is_empty() {
        undo_base.to_string()
    } else {
        format!("{undo_base}\t{}", snap.config.hotkey_undo)
    };
    let undo_item = MenuItem::with_id("undo_redact", undo_label, snap.has_last_original, None);

    let pause_base = if snap.paused {
        "恢复自动打码"
    } else {
        "暂停自动打码"
    };
    let pause_label = if snap.config.hotkey_pause.is_empty() {
        pause_base.to_string()
    } else {
        format!("{pause_base}\t{}", snap.config.hotkey_pause)
    };
    let pause_item = MenuItem::with_id("toggle_pause", pause_label, true, None);
    let hotkeys_item = MenuItem::with_id("open_hotkeys", "快捷键设置...", true, None);

    // 打码方式 submenu
    let mode_sub = Submenu::new("打码方式", true);
    let m_blur = CheckMenuItem::with_id(
        "mode_blur",
        "高斯模糊",
        true,
        snap.config.mode == RedactionMode::Blur,
        None,
    );
    let m_mosaic = CheckMenuItem::with_id(
        "mode_mosaic",
        "像素马赛克",
        true,
        snap.config.mode == RedactionMode::Mosaic,
        None,
    );
    let m_solid = CheckMenuItem::with_id(
        "mode_solid",
        "纯色遮挡",
        true,
        snap.config.mode == RedactionMode::Solid,
        None,
    );
    mode_sub.append_items(&[&m_blur, &m_mosaic, &m_solid])?;

    // 保护区域 submenu
    let cat_sub = Submenu::new("保护区域", true);
    for cat in ["chat_sidebar", "contact_list", "project_tree", "browser_tabs"] {
        let checked = snap.config.categories.iter().any(|c| c == cat);
        let item = CheckMenuItem::with_id(
            format!("cat_{cat}"),
            category_label(cat),
            true,
            checked,
            None,
        );
        cat_sub.append(&item)?;
    }

    // 更多设置 submenu (compact presets, zero UI bloat)
    let more_sub = Submenu::new("更多设置", true);
    for (val, lbl) in [(10u32, "打码强度：轻度 (10)"), (16, "打码强度：标准 (16)"), (24, "打码强度：重度 (24)")] {
        let item = CheckMenuItem::with_id(
            format!("strength_{val}"),
            lbl,
            true,
            snap.config.strength == val,
            None,
        );
        more_sub.append(&item)?;
    }
    more_sub.append(&PredefinedMenuItem::separator())?;

    for m in &snap.models {
        let active = snap.active_model_id.as_deref() == Some(m.id.as_str());
        let mb = m.size_bytes as f64 / (1024.0 * 1024.0);
        let item = CheckMenuItem::with_id(
            format!("model_{}", m.id),
            format!("模型：{} ({}, {:.0} MB)", m.id, m.backbone, mb),
            true,
            active,
            None,
        );
        more_sub.append(&item)?;
    }
    more_sub.append(&PredefinedMenuItem::separator())?;

    let dml_item = CheckMenuItem::with_id(
        "toggle_directml",
        "DirectML GPU 加速",
        true,
        snap.config.use_directml,
        None,
    );
    let beep_item = CheckMenuItem::with_id(
        "toggle_beep",
        "打码完成提示音",
        true,
        snap.config.beep_on_redact,
        None,
    );
    let autostart_item = CheckMenuItem::with_id(
        "toggle_autostart",
        "开机自动启动",
        true,
        snap.config.autostart,
        None,
    );
    let open_dir_item = MenuItem::with_id("open_data_dir", "打开配置与模型目录", true, None);
    more_sub.append_items(&[
        &dml_item,
        &beep_item,
        &autostart_item,
        &PredefinedMenuItem::separator(),
        &open_dir_item,
    ])?;

    let quit_item = MenuItem::with_id("quit", "退出", true, None);

    menu.append_items(&[
        &status_item,
        &PredefinedMenuItem::separator(),
        &undo_item,
        &pause_item,
        &PredefinedMenuItem::separator(),
        &mode_sub,
        &cat_sub,
        &hotkeys_item,
        &more_sub,
        &PredefinedMenuItem::separator(),
        &quit_item,
    ])?;

    Ok(menu)
}

pub struct TrayController {
    tray: TrayIcon,
    active_icon: Icon,
    paused_icon: Icon,
    last_paused: bool,
}

impl TrayController {
    pub fn new(snap: &TraySnapshot) -> Result<Self> {
        let (active_icon, paused_icon) = load_tray_icons()?;
        let menu = build_menu(snap)?;
        let initial_icon = if snap.paused {
            paused_icon.clone()
        } else {
            active_icon.clone()
        };

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(format_tooltip(snap))
            .with_icon(initial_icon)
            .with_menu_on_left_click(true)
            .with_menu_on_right_click(true)
            .build()
            .context("Failed to create Windows system tray icon")?;

        Ok(Self {
            tray,
            active_icon,
            paused_icon,
            last_paused: snap.paused,
        })
    }

    pub fn refresh(&mut self, snap: &TraySnapshot) {
        if let Ok(menu) = build_menu(snap) {
            self.tray.set_menu(Some(Box::new(menu)));
        }
        let _ = self.tray.set_tooltip(Some(format_tooltip(snap)));
        if self.last_paused != snap.paused {
            self.last_paused = snap.paused;
            let icon = if snap.paused {
                self.paused_icon.clone()
            } else {
                self.active_icon.clone()
            };
            let _ = self.tray.set_icon(Some(icon));
        }
    }
}
