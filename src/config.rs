use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::detector::{RedactionMode, PRIVACY_CLASSES};
use crate::hotkeys::{parse_hotkey, DEFAULT_HOTKEY_PAUSE, DEFAULT_HOTKEY_UNDO};

pub const CURRENT_CONFIG_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(default = "default_legacy_version")]
    pub config_version: u32,
    pub mode: RedactionMode,
    pub strength: u32,
    pub pad: u32,
    pub conf_thresh: f32,
    /// Optional per-class confidence threshold overrides (e.g. `{"browser_tabs": 0.38}`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub class_thresholds: HashMap<String, f32>,
    pub merge_strips: bool,
    pub min_size: u32,
    pub categories: Vec<String>,
    pub selected_model: String,
    pub use_directml: bool,
    pub beep_on_redact: bool,
    /// Show a brief non-activating bottom-right native pill toast after auto-redaction or undo.
    pub show_toast: bool,
    pub autostart: bool,
    /// Use Windows Task Scheduler (`ONLOGON` + `HighestAvailable`) for UAC-free Administrator startup.
    pub elevated_autostart: bool,
    pub hotkey_undo: String,
    pub hotkey_pause: String,
    /// Automatically unload ONNX session after N seconds of inactivity to keep idle RAM ~15-25 MB.
    /// Set to `0` to keep the session permanently loaded in memory.
    pub idle_unload_secs: u64,
    /// Mark restored unredacted originals so Windows `Win+V` clipboard history & cloud sync ignore them.
    pub exclude_clipboard_history: bool,
    /// UI language (`"auto"`, `"zh-CN"`, `"zh-TW"`, `"en"`, `"ja"`, `"ko"`). Defaults to OS language.
    #[serde(default = "default_auto_lang", skip_serializing_if = "is_auto_lang")]
    pub language: String,
}

fn default_legacy_version() -> u32 {
    0
}

fn default_auto_lang() -> String {
    "auto".to_string()
}

fn is_auto_lang(s: &str) -> bool {
    let t = s.trim();
    t.is_empty() || t.eq_ignore_ascii_case("auto")
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: CURRENT_CONFIG_VERSION,
            mode: RedactionMode::Blur,
            strength: 16,
            pad: 4,
            conf_thresh: 0.45,
            class_thresholds: HashMap::new(),
            merge_strips: true,
            min_size: 120,
            categories: PRIVACY_CLASSES
                .iter()
                .map(|(_, name, _)| (*name).to_string())
                .collect(),
            selected_model: "v6_s_int8".to_string(),
            use_directml: false,
            beep_on_redact: false,
            show_toast: true,
            autostart: true,
            elevated_autostart: false,
            hotkey_undo: DEFAULT_HOTKEY_UNDO.to_string(),
            hotkey_pause: DEFAULT_HOTKEY_PAUSE.to_string(),
            idle_unload_secs: 180,
            exclude_clipboard_history: true,
            language: default_auto_lang(),
        }
    }
}

impl AppConfig {
    pub fn sanitized(mut self) -> Self {
        self.strength = self.strength.clamp(4, 40);
        self.pad = self.pad.clamp(0, 24);
        self.conf_thresh = self.conf_thresh.clamp(0.15, 0.90);
        self.min_size = self.min_size.clamp(16, 2000);
        let valid: HashSet<&str> = PRIVACY_CLASSES.iter().map(|(_, n, _)| *n).collect();
        self.categories.retain(|c| valid.contains(c.as_str()));
        self.class_thresholds.retain(|k, v| {
            if valid.contains(k.as_str()) && v.is_finite() {
                *v = v.clamp(0.15, 0.90);
                true
            } else {
                false
            }
        });
        self.selected_model = "v6_s_int8".to_string();
        self.use_directml = false;
        if self.elevated_autostart {
            self.autostart = true;
        }
        if self.language.trim().is_empty() {
            self.language = default_auto_lang();
        }
        self.hotkey_undo = match parse_hotkey(&self.hotkey_undo) {
            Ok(Some(hk)) => hk.to_canonical_string(),
            Ok(None) => String::new(),
            Err(_) => DEFAULT_HOTKEY_UNDO.to_string(),
        };
        self.hotkey_pause = match parse_hotkey(&self.hotkey_pause) {
            Ok(Some(hk)) => hk.to_canonical_string(),
            Ok(None) => String::new(),
            Err(_) => DEFAULT_HOTKEY_PAUSE.to_string(),
        };
        self
    }

    pub fn enabled_category_set(&self) -> HashSet<String> {
        self.categories.iter().cloned().collect()
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("ui-privacy-redact-desktop");
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("ui-privacy-redact-desktop");
    }
    PathBuf::from("ui-privacy-redact-desktop-data")
}

pub fn config_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn load_config() -> AppConfig {
    let path = config_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return AppConfig::default();
    };
    let mut cfg = serde_json::from_str::<AppConfig>(text.trim_start_matches('\u{feff}'))
        .map(AppConfig::sanitized)
        .unwrap_or_default();
    if cfg.config_version < CURRENT_CONFIG_VERSION {
        if (cfg.conf_thresh - 0.50).abs() < 0.01 || (cfg.conf_thresh - 0.32).abs() < 0.01 {
            cfg.conf_thresh = 0.45;
        }
        cfg.config_version = CURRENT_CONFIG_VERSION;
        let _ = save_config(&cfg);
    }
    cfg
}

pub fn save_config(cfg: &AppConfig) -> Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create config dir {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(cfg)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)?;
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    fs::rename(&tmp, &path)?;
    Ok(())
}
