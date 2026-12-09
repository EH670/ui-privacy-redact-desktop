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
        "chat_sidebar" => "聊天侧栏",
        "contact_list" => "联系人列表",
        "project_tree" => "项目文件树",
        "browser_tabs" => "浏览器标签栏",
        _ => "未知区域",
    }
}

fn model_label(id: &str, size_bytes: u64) -> String {
    let mb = size_bytes as f64 / (1024.0 * 1024.0);
    let name = match id {
        "v6_n_int8" => "v6_n INT8",
        "v6_s_int8" => "v6_s INT8",
        "v6_n" => "v6_n FP32",
        "v6_s" => "v6_s FP32",
        other => other,
    };
    format!("{name} ({mb:.1} MB)")
}

pub fn format_tooltip(snap: &TraySnapshot) -> String {
    if let Some(dl) = &snap.download_message {
        return format!("UI Privacy Redact · {dl}");
    }
    if let Some(err) = &snap.status_error {
        return format!("UI Privacy Redact · 错误: {err}");
    }
    if !snap.model_ready {
        return "UI Privacy Redact · 准备中...".to_string();
    }
    if snap.paused {
        return "UI Privacy Redact · 已暂停".to_string();
    }
    if snap.stats.redacted > 0 {
        format!("UI Privacy Redact · 已打码 {} 张", snap.stats.redacted)
    } else {
        "UI Privacy Redact · 运行中".to_string()
    }
}

pub fn build_menu(snap: &TraySnapshot) -> Result<Menu> {
    let status_text = if let Some(dl) = &snap.download_message {
        dl.clone()
    } else if let Some(err) = &snap.status_error {
        format!("错误：{err}")
    } else if !snap.model_ready {
        "正在初始化模型...".to_string()
    } else if snap.paused {
        "已暂停".to_string()
    } else if snap.stats.redacted > 0 {
        format!("运行中 · 已打码 {} 张", snap.stats.redacted)
    } else {
        "运行中".to_string()
    };

    let menu = Menu::new();
    let status_item = MenuItem::with_id("status", status_text, false, None);
    let undo_base = if snap.last_showing_original {
        "恢复打码"
    } else {
        "撤回打码"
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
    let hotkeys_item = MenuItem::with_id("open_hotkeys", "快捷键...", true, None);

    // 打码方式 (模式 + 强度合在一个紧凑子菜单)
    let mode_sub = Submenu::new("打码方式", true);
    let m_blur = CheckMenuItem::with_id(
        "mode_blur",
        "模糊",
        true,
        snap.config.mode == RedactionMode::Blur,
        None,
    );
    let m_mosaic = CheckMenuItem::with_id(
        "mode_mosaic",
        "马赛克",
        true,
        snap.config.mode == RedactionMode::Mosaic,
        None,
    );
    let m_solid = CheckMenuItem::with_id(
        "mode_solid",
        "纯色",
        true,
        snap.config.mode == RedactionMode::Solid,
        None,
    );
    mode_sub.append_items(&[
        &m_blur,
        &m_mosaic,
        &m_solid,
        &PredefinedMenuItem::separator(),
    ])?;
    for (val, lbl) in [(10u32, "强度：轻"), (16, "强度：中"), (24, "强度：重")] {
        let item = CheckMenuItem::with_id(
            format!("strength_{val}"),
            lbl,
            true,
            snap.config.strength == val,
            None,
        );
        mode_sub.append(&item)?;
    }

    // 保护区域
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

    // 设置 (折叠模型与灵敏度为二级子菜单，避免单层堆砌)
    let more_sub = Submenu::new("设置", true);

    let model_sub = Submenu::new("模型", true);
    for m in &snap.models {
        let active = snap.active_model_id.as_deref() == Some(m.id.as_str());
        let item = CheckMenuItem::with_id(
            format!("model_{}", m.id),
            model_label(&m.id, m.size_bytes),
            true,
            active,
            None,
        );
        model_sub.append(&item)?;
    }

    let conf_sub = Submenu::new("灵敏度", true);
    for (val, id, lbl) in [
        (0.35f32, "conf_35", "高"),
        (0.50f32, "conf_50", "标准"),
        (0.65f32, "conf_65", "严格"),
    ] {
        let item = CheckMenuItem::with_id(
            id,
            lbl,
            true,
            (snap.config.conf_thresh - val).abs() < 0.03,
            None,
        );
        conf_sub.append(&item)?;
    }

    let toast_item = CheckMenuItem::with_id(
        "toggle_toast",
        "轻提示",
        true,
        snap.config.show_toast,
        None,
    );
    let beep_item = CheckMenuItem::with_id(
        "toggle_beep",
        "提示音",
        true,
        snap.config.beep_on_redact,
        None,
    );
    let idle_item = CheckMenuItem::with_id(
        "toggle_idle_unload",
        "空闲休眠",
        true,
        snap.config.idle_unload_secs > 0,
        None,
    );
    let hist_item = CheckMenuItem::with_id(
        "toggle_exclude_history",
        "撤回不入历史",
        true,
        snap.config.exclude_clipboard_history,
        None,
    );
    let dml_item = CheckMenuItem::with_id(
        "toggle_directml",
        "GPU 加速",
        true,
        snap.config.use_directml,
        None,
    );
    let autostart_item = CheckMenuItem::with_id(
        "toggle_autostart",
        "开机自启",
        true,
        snap.config.autostart,
        None,
    );
    let open_dir_item = MenuItem::with_id("open_data_dir", "打开数据目录", true, None);
    more_sub.append_items(&[
        &model_sub,
        &conf_sub,
        &PredefinedMenuItem::separator(),
        &toast_item,
        &beep_item,
        &idle_item,
        &hist_item,
        &dml_item,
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
