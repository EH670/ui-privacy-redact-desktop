use anyhow::{Context, Result};
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::clipboard::is_system_light_taskbar;
use crate::detector::RedactionMode;
use crate::i18n::{fmt_redacted_count_tooltip, fmt_status_running_count, tr};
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
    let s = tr();
    match cat {
        "chat_sidebar" => s.cat_chat_sidebar,
        "contact_list" => s.cat_contact_list,
        "project_tree" => s.cat_project_tree,
        "browser_tabs" => s.cat_browser_tabs,
        _ => s.cat_unknown,
    }
}

pub fn format_tooltip(snap: &TraySnapshot) -> String {
    let s = tr();
    if let Some(dl) = &snap.download_message {
        return format!("UI Privacy Redact · {dl}");
    }
    if let Some(err) = &snap.status_error {
        return format!("UI Privacy Redact · {}{err}", s.status_error_prefix);
    }
    if !snap.model_ready {
        return format!("UI Privacy Redact · {}", s.status_preparing);
    }
    if snap.paused {
        return format!("UI Privacy Redact · {}", s.status_paused);
    }
    if snap.stats.redacted > 0 {
        fmt_redacted_count_tooltip(snap.stats.redacted)
    } else {
        format!("UI Privacy Redact · {}", s.status_running)
    }
}

pub fn build_menu(snap: &TraySnapshot) -> Result<Menu> {
    let s = tr();
    let mut status_text = if let Some(dl) = &snap.download_message {
        dl.clone()
    } else if let Some(err) = &snap.status_error {
        format!("{}{err}", s.status_error_prefix)
    } else if !snap.model_ready {
        s.status_initializing.to_string()
    } else if snap.paused {
        s.status_paused.to_string()
    } else if snap.stats.redacted > 0 {
        fmt_status_running_count(snap.stats.redacted)
    } else {
        s.status_running.to_string()
    };
    if snap.is_elevated && snap.download_message.is_none() && snap.status_error.is_none() {
        status_text = format!("{status_text} · {}", s.status_admin_badge);
    }

    let menu = Menu::new();
    let status_item = MenuItem::with_id("status", status_text, false, None);
    let undo_base = if snap.last_showing_original {
        s.menu_redo
    } else {
        s.menu_undo
    };
    let undo_label = if snap.config.hotkey_undo.is_empty() {
        undo_base.to_string()
    } else {
        format!("{undo_base}\t{}", snap.config.hotkey_undo)
    };
    let undo_item = MenuItem::with_id("undo_redact", undo_label, snap.has_last_original, None);

    let pause_base = if snap.paused {
        s.menu_resume
    } else {
        s.menu_pause
    };
    let pause_label = if snap.config.hotkey_pause.is_empty() {
        pause_base.to_string()
    } else {
        format!("{pause_base}\t{}", snap.config.hotkey_pause)
    };
    let pause_item = MenuItem::with_id("toggle_pause", pause_label, true, None);
    let hotkeys_item = MenuItem::with_id("open_hotkeys", s.menu_hotkeys, true, None);

    let mode_sub = Submenu::new(s.menu_mode, true);
    let m_blur = CheckMenuItem::with_id(
        "mode_blur",
        s.mode_blur,
        true,
        snap.config.mode == RedactionMode::Blur,
        None,
    );
    let m_mosaic = CheckMenuItem::with_id(
        "mode_mosaic",
        s.mode_mosaic,
        true,
        snap.config.mode == RedactionMode::Mosaic,
        None,
    );
    let m_solid = CheckMenuItem::with_id(
        "mode_solid",
        s.mode_solid,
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
    for (val, lbl) in [
        (10u32, s.strength_light),
        (16, s.strength_medium),
        (24, s.strength_heavy),
    ] {
        let item = CheckMenuItem::with_id(
            format!("strength_{val}"),
            lbl,
            true,
            snap.config.strength == val,
            None,
        );
        mode_sub.append(&item)?;
    }

    let cat_sub = Submenu::new(s.menu_regions, true);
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

    let more_sub = Submenu::new(s.menu_settings, true);

    let conf_sub = Submenu::new(s.menu_sensitivity, true);
    for (val, id, lbl) in [
        (0.30f32, "conf_30", s.sens_high),
        (0.45f32, "conf_45", s.sens_standard),
        (0.60f32, "conf_60", s.sens_strict),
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
        s.opt_toast,
        true,
        snap.config.show_toast,
        None,
    );
    let beep_item = CheckMenuItem::with_id(
        "toggle_beep",
        s.opt_beep,
        true,
        snap.config.beep_on_redact,
        None,
    );
    let idle_item = CheckMenuItem::with_id(
        "toggle_idle_unload",
        s.opt_idle_sleep,
        true,
        snap.config.idle_unload_secs > 0,
        None,
    );
    let hist_item = CheckMenuItem::with_id(
        "toggle_exclude_history",
        s.opt_exclude_history,
        true,
        snap.config.exclude_clipboard_history,
        None,
    );
    let autostart_item = CheckMenuItem::with_id(
        "toggle_autostart",
        s.opt_autostart,
        true,
        snap.config.autostart,
        None,
    );
    let elevated_autostart_item = CheckMenuItem::with_id(
        "toggle_elevated_autostart",
        s.opt_elevated_autostart,
        true,
        snap.config.elevated_autostart,
        None,
    );
    let open_dir_item = MenuItem::with_id("open_data_dir", s.opt_open_data_dir, true, None);
    more_sub.append_items(&[
        &conf_sub,
        &PredefinedMenuItem::separator(),
        &toast_item,
        &beep_item,
        &idle_item,
        &hist_item,
        &autostart_item,
        &elevated_autostart_item,
        &PredefinedMenuItem::separator(),
        &open_dir_item,
    ])?;

    let quit_item = MenuItem::with_id("quit", s.menu_quit, true, None);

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
