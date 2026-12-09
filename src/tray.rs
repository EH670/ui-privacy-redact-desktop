use anyhow::{Context, Result};
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::clipboard::is_system_light_taskbar;
use crate::detector::RedactionMode;
use crate::watcher::TraySnapshot;

const EMBEDDED_ICON_PNG: &[u8] = include_bytes!("../icons/32x32.png");

struct IconSet {
    active_dark: Icon,
    active_light: Icon,
    paused_dark: Icon,
    paused_light: Icon,
}

fn tint_rgba(base: &[u8], r: u8, g: u8, b: u8, alpha_pct: u16) -> Vec<u8> {
    let mut out = base.to_vec();
    for px in out.chunks_exact_mut(4) {
        if px[3] == 0 {
            continue;
        }
        px[0] = r;
        px[1] = g;
        px[2] = b;
        px[3] = ((px[3] as u16 * alpha_pct) / 100) as u8;
    }
    out
}

fn load_tray_icons() -> Result<IconSet> {
    let img = image::load_from_memory(EMBEDDED_ICON_PNG)
        .context("Failed to decode embedded 32x32 tray PNG")?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let base = img.into_raw();

    let active_dark =
        Icon::from_rgba(base.clone(), w, h).context("Failed to build dark active icon")?;
    let active_light = Icon::from_rgba(tint_rgba(&base, 30, 41, 59, 95), w, h)
        .context("Failed to build light active icon")?;
    let paused_dark = Icon::from_rgba(tint_rgba(&base, 245, 180, 55, 88), w, h)
        .context("Failed to build dark paused icon")?;
    let paused_light = Icon::from_rgba(tint_rgba(&base, 217, 119, 6, 95), w, h)
        .context("Failed to build light paused icon")?;

    Ok(IconSet {
        active_dark,
        active_light,
        paused_dark,
        paused_light,
    })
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
    if !snap.model_ready {
        return "UI Privacy Redact — 正在准备模型...".to_string();
    }
    if snap.paused {
        return format!(
            "UI Privacy Redact — 已暂停 (本次已打码 {} 张)",
            snap.stats.redacted
        );
    }
    let mode_tag = if snap.detector_loaded {
        snap.active_provider.as_str()
    } else {
        "省内存休眠中"
    };
    format!(
        "UI Privacy Redact — 监听中 ({} · {} · 已打码 {} 张)",
        snap.active_model_id.as_deref().unwrap_or(""),
        mode_tag,
        snap.stats.redacted
    )
}

pub fn build_menu(snap: &TraySnapshot) -> Result<Menu> {
    let status_text = if let Some(dl) = &snap.download_message {
        format!("状态：{dl}")
    } else if let Some(err) = &snap.status_error {
        format!("状态：加载失败 ({err})")
    } else if !snap.model_ready {
        "状态：正在初始化模型...".to_string()
    } else if snap.paused {
        format!("状态：已暂停 · 已打码 {} 张", snap.stats.redacted)
    } else if !snap.detector_loaded {
        format!(
            "状态：监听待命 ({} · 省内存) · 已打码 {} 张",
            snap.active_model_id.as_deref().unwrap_or(""),
            snap.stats.redacted
        )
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

    // 更多设置 submenu
    let more_sub = Submenu::new("更多设置", true);
    for (val, lbl) in [
        (10u32, "打码强度：轻度 (10)"),
        (16, "打码强度：标准 (16)"),
        (24, "打码强度：重度 (24)"),
    ] {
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

    for (val, id, lbl) in [
        (0.35f32, "conf_35", "灵敏度：高召回 (0.35)"),
        (0.50f32, "conf_50", "灵敏度：标准 (0.50)"),
        (0.65f32, "conf_65", "灵敏度：严格 (0.65)"),
    ] {
        let item = CheckMenuItem::with_id(
            id,
            lbl,
            true,
            (snap.config.conf_thresh - val).abs() < 0.03,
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
        "DirectML GPU 加速 (极速/高内存)",
        true,
        snap.config.use_directml,
        None,
    );
    let idle_item = CheckMenuItem::with_id(
        "toggle_idle_unload",
        "空闲 3 分钟自动休眠 (省内存)",
        true,
        snap.config.idle_unload_secs > 0,
        None,
    );
    let hist_item = CheckMenuItem::with_id(
        "toggle_exclude_history",
        "撤回原图不进剪贴板历史 (Win+V)",
        true,
        snap.config.exclude_clipboard_history,
        None,
    );
    let toast_item = CheckMenuItem::with_id(
        "toggle_toast",
        "打码后右下角轻提示",
        true,
        snap.config.show_toast,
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
        &idle_item,
        &hist_item,
        &toast_item,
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
    icons: IconSet,
    last_paused: bool,
    last_light_theme: bool,
}

impl TrayController {
    fn pick_icon(&self, paused: bool, light_theme: bool) -> Icon {
        match (paused, light_theme) {
            (false, false) => self.icons.active_dark.clone(),
            (false, true) => self.icons.active_light.clone(),
            (true, false) => self.icons.paused_dark.clone(),
            (true, true) => self.icons.paused_light.clone(),
        }
    }

    pub fn new(snap: &TraySnapshot) -> Result<Self> {
        let icons = load_tray_icons()?;
        let menu = build_menu(snap)?;
        let light = is_system_light_taskbar();
        let initial_icon = match (snap.paused, light) {
            (false, false) => icons.active_dark.clone(),
            (false, true) => icons.active_light.clone(),
            (true, false) => icons.paused_dark.clone(),
            (true, true) => icons.paused_light.clone(),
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
            icons,
            last_paused: snap.paused,
            last_light_theme: light,
        })
    }

    pub fn refresh(&mut self, snap: &TraySnapshot) {
        if let Ok(menu) = build_menu(snap) {
            self.tray.set_menu(Some(Box::new(menu)));
        }
        let _ = self.tray.set_tooltip(Some(format_tooltip(snap)));
        let light = is_system_light_taskbar();
        if self.last_paused != snap.paused || self.last_light_theme != light {
            self.last_paused = snap.paused;
            self.last_light_theme = light;
            let icon = self.pick_icon(snap.paused, light);
            let _ = self.tray.set_icon(Some(icon));
        }
    }
}
