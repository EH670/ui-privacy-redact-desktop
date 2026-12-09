use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use image::RgbImage;
use sha2::{Digest, Sha256};

use crate::clipboard::{
    get_clipboard_sequence, play_notify_beep, read_clipboard_image, write_clipboard_image,
    HotkeyStatus,
};
use crate::config::{save_config, AppConfig};
use crate::detector::{
    merge_horizontal_tab_strips, redact_image, DetectOptions, Detection, UIPrivacyDetector,
};
use crate::manifest::{DownloadProgress, ModelEntry, ModelManifest};

const MAX_SEEN_HASHES: usize = 32;

#[derive(Debug, Clone, Default)]
pub struct WatcherStats {
    pub checked: u64,
    pub redacted: u64,
    pub clean: u64,
    pub restored: u64,
    pub skipped_small: u64,
    pub errors: u64,
}

#[derive(Debug, Clone)]
pub struct TraySnapshot {
    pub paused: bool,
    pub detector_ready: bool,
    pub active_model_id: Option<String>,
    pub active_provider: String,
    pub status_error: Option<String>,
    pub download_message: Option<String>,
    pub has_last_original: bool,
    pub last_showing_original: bool,
    pub config: AppConfig,
    pub hotkeys: HotkeyStatus,
    pub stats: WatcherStats,
    pub models: Vec<ModelEntry>,
}

#[derive(Debug, Clone)]
pub enum WatchOutcome {
    Ignored,
    SkippedSmall,
    Clean,
    Redacted { count: usize, inference_ms: f64 },
    Error(String),
}

pub struct SeenRing {
    order: VecDeque<String>,
    set: HashSet<String>,
    capacity: usize,
}

impl SeenRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            order: VecDeque::with_capacity(capacity),
            set: HashSet::with_capacity(capacity),
            capacity: capacity.max(4),
        }
    }

    pub fn contains(&self, fp: &str) -> bool {
        self.set.contains(fp)
    }

    pub fn remember(&mut self, fp: String) {
        if self.set.contains(&fp) {
            return;
        }
        self.order.push_back(fp.clone());
        self.set.insert(fp);
        while self.order.len() > self.capacity {
            if let Some(old) = self.order.pop_front() {
                self.set.remove(&old);
            }
        }
    }
}

/// Deterministic SHA-256 content fingerprint of an RGB image (`{w}x{h}:` + raw RGB bytes).
pub fn image_fingerprint(img: &RgbImage) -> String {
    let mut hasher = Sha256::new();
    let header = format!("{}x{}:", img.width(), img.height());
    hasher.update(header.as_bytes());
    hasher.update(img.as_raw());
    hex::encode(hasher.finalize())
}

pub fn filter_and_merge_detections(
    raw_detections: &[Detection],
    cfg: &AppConfig,
) -> Vec<Detection> {
    let enabled = cfg.enabled_category_set();
    let mut filtered: Vec<Detection> = raw_detections
        .iter()
        .filter(|d| d.confidence >= cfg.conf_thresh && enabled.contains(&d.category))
        .cloned()
        .collect();
    if cfg.merge_strips {
        filtered = merge_horizontal_tab_strips(filtered, 130, 120, 0.45);
    }
    filtered.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    filtered
}

struct LastRedactionPair {
    original: RgbImage,
    original_fp: String,
    redacted: RgbImage,
    redacted_fp: String,
    /// `false` = clipboard holds redacted image; `true` = toggled back to original.
    showing_original: bool,
    /// Last clipboard sequence number written by us for this screenshot pair.
    managed_seq: u32,
}

struct RuntimeInner {
    config: AppConfig,
    paused: bool,
    active_model_id: Option<String>,
    active_provider: String,
    status_error: Option<String>,
    download_message: Option<String>,
    hotkeys: HotkeyStatus,
    last_seq: Option<u32>,
    seen_hashes: SeenRing,
    last_pair: Option<LastRedactionPair>,
    stats: WatcherStats,
}

pub struct AppState {
    pub manifest: ModelManifest,
    detector: Mutex<Option<UIPrivacyDetector>>,
    inner: Mutex<RuntimeInner>,
}

impl AppState {
    pub fn new(manifest: ModelManifest, config: AppConfig) -> Self {
        let initial_seq = get_clipboard_sequence();
        Self {
            manifest,
            detector: Mutex::new(None),
            inner: Mutex::new(RuntimeInner {
                config,
                paused: false,
                active_model_id: None,
                active_provider: "None".to_string(),
                status_error: None,
                download_message: None,
                hotkeys: HotkeyStatus::default(),
                last_seq: Some(initial_seq),
                seen_hashes: SeenRing::new(MAX_SEEN_HASHES),
                last_pair: None,
                stats: WatcherStats::default(),
            }),
        }
    }

    pub fn set_hotkeys(&self, hotkeys: HotkeyStatus) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.hotkeys = hotkeys;
        }
    }

    pub fn model_entry(&self, model_id: &str) -> Option<ModelEntry> {
        self.manifest
            .models
            .iter()
            .find(|m| m.id == model_id)
            .cloned()
    }

    pub fn selected_model_entry(&self) -> ModelEntry {
        let selected = self
            .inner
            .lock()
            .map(|g| g.config.selected_model.clone())
            .unwrap_or_else(|_| self.manifest.default_model.clone());
        self.model_entry(&selected)
            .or_else(|| self.model_entry(&self.manifest.default_model))
            .or_else(|| self.manifest.models.first().cloned())
            .expect("models-manifest.json must contain at least one model")
    }

    pub fn set_download_progress(&self, progress: Option<DownloadProgress>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.download_message = progress.map(|p| p.message);
        }
    }

    pub fn set_status_error(&self, err: Option<String>) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.status_error = err;
        }
    }

    pub fn load_verified_model_path(
        &self,
        model_id: &str,
        path: &Path,
        prefer_directml: bool,
    ) -> Result<String> {
        let det = UIPrivacyDetector::load(path, prefer_directml)?;
        let provider = det.provider_name.clone();

        {
            let mut det_guard = self
                .detector
                .lock()
                .map_err(|_| anyhow!("detector lock poisoned"))?;
            *det_guard = Some(det);
        }

        if let Ok(mut inner) = self.inner.lock() {
            inner.active_model_id = Some(model_id.to_string());
            inner.active_provider = provider.clone();
            inner.status_error = None;
            inner.download_message = None;
            inner.config.selected_model = model_id.to_string();
            let _ = save_config(&inner.config);
        }

        Ok(provider)
    }

    pub fn snapshot(&self) -> TraySnapshot {
        let inner = self.inner.lock().unwrap();
        TraySnapshot {
            paused: inner.paused,
            detector_ready: inner.active_model_id.is_some(),
            active_model_id: inner.active_model_id.clone(),
            active_provider: inner.active_provider.clone(),
            status_error: inner.status_error.clone(),
            download_message: inner.download_message.clone(),
            has_last_original: inner.last_pair.is_some(),
            last_showing_original: inner
                .last_pair
                .as_ref()
                .map(|p| p.showing_original)
                .unwrap_or(false),
            config: inner.config.clone(),
            hotkeys: inner.hotkeys,
            stats: inner.stats.clone(),
            models: self.manifest.models.clone(),
        }
    }

    pub fn config(&self) -> AppConfig {
        self.inner.lock().unwrap().config.clone()
    }

    pub fn mutate_config<F>(&self, f: F) -> Result<()>
    where
        F: FnOnce(&mut AppConfig),
    {
        let mut inner = self.inner.lock().unwrap();
        f(&mut inner.config);
        inner.config = inner.config.clone().sanitized();
        save_config(&inner.config)?;
        Ok(())
    }

    pub fn toggle_pause(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        inner.paused = !inner.paused;
        if !inner.paused {
            // Sync clipboard sequence so screenshots copied while paused are NOT retroactively redacted.
            inner.last_seq = Some(get_clipboard_sequence());
        }
        inner.paused
    }

    /// Toggle the last redacted screenshot between unredacted original and redacted version.
    ///
    /// - 1st press: redacted -> original (`Ok(Some(true))`)
    /// - 2nd press: original -> redacted (`Ok(Some(false))`)
    /// - When `require_active_clipboard` is true (used for pass-through `Ctrl+Z`), skips toggling
    ///   if the user has already copied something else to the clipboard.
    pub fn toggle_last_redaction(&self, require_active_clipboard: bool) -> Result<Option<bool>> {
        let cur_seq = if require_active_clipboard {
            Some(get_clipboard_sequence())
        } else {
            None
        };

        let (target_img, next_showing_original, beep) = {
            let mut inner = self.inner.lock().unwrap();
            let Some(pair) = inner.last_pair.as_ref() else {
                return Ok(None);
            };
            if let Some(seq) = cur_seq {
                if seq != pair.managed_seq {
                    return Ok(None);
                }
            }
            let next_original = !pair.showing_original;
            let (img, fp) = if next_original {
                (pair.original.clone(), pair.original_fp.clone())
            } else {
                (pair.redacted.clone(), pair.redacted_fp.clone())
            };
            // Arm hash guard BEFORE writing back so our own write never re-triggers detection
            inner.seen_hashes.remember(fp);
            (img, next_original, inner.config.beep_on_redact)
        };

        let new_seq = write_clipboard_image(&target_img)?;
        {
            let mut inner = self.inner.lock().unwrap();
            inner.last_seq = Some(new_seq);
            if let Some(pair) = inner.last_pair.as_mut() {
                pair.showing_original = next_showing_original;
                pair.managed_seq = new_seq;
            }
            if next_showing_original {
                inner.stats.restored += 1;
            }
        }
        if beep {
            play_notify_beep();
        }
        Ok(Some(next_showing_original))
    }

    pub fn handle_clipboard_update(&self, seq: u32) -> WatchOutcome {
        let cfg = {
            let mut inner = self.inner.lock().unwrap();
            if inner.paused {
                inner.last_seq = Some(seq);
                return WatchOutcome::Ignored;
            }
            if inner.last_seq == Some(seq) {
                return WatchOutcome::Ignored;
            }
            inner.last_seq = Some(seq);
            inner.config.clone()
        };

        let img = match read_clipboard_image() {
            Ok(Some(img)) => img,
            Ok(None) => return WatchOutcome::Ignored,
            Err(err) => {
                let mut inner = self.inner.lock().unwrap();
                inner.stats.errors += 1;
                return WatchOutcome::Error(format!("Clipboard read failed: {err}"));
            }
        };

        let (w, h) = img.dimensions();
        let fp = image_fingerprint(&img);

        {
            let mut inner = self.inner.lock().unwrap();
            if inner.seen_hashes.contains(&fp) {
                return WatchOutcome::Ignored;
            }
            if w < cfg.min_size || h < cfg.min_size {
                inner.seen_hashes.remember(fp);
                inner.stats.skipped_small += 1;
                return WatchOutcome::SkippedSmall;
            }
            inner.seen_hashes.remember(fp.clone());
            inner.stats.checked += 1;
        }

        let opts = DetectOptions {
            conf_thresh: cfg.conf_thresh,
            iou_thresh: 0.45,
            categories: Some(cfg.enabled_category_set()),
            class_thresholds: None,
            merge_strips: cfg.merge_strips,
        };

        let (dets, ms) = {
            let mut det_guard = self.detector.lock().unwrap();
            let Some(det) = det_guard.as_mut() else {
                return WatchOutcome::Ignored;
            };
            match det.detect(&img, &opts) {
                Ok(res) => res,
                Err(err) => {
                    drop(det_guard);
                    let mut inner = self.inner.lock().unwrap();
                    inner.stats.errors += 1;
                    return WatchOutcome::Error(format!("ONNX inference failed: {err}"));
                }
            }
        };

        // Zero-detection passthrough: leave clipboard completely untouched!
        if dets.is_empty() {
            let mut inner = self.inner.lock().unwrap();
            inner.stats.clean += 1;
            return WatchOutcome::Clean;
        }

        let redacted = redact_image(&img, &dets, cfg.mode, cfg.strength, cfg.pad);
        let redacted_fp = image_fingerprint(&redacted);

        // Arm hash guard BEFORE writing back to prevent re-trigger loop
        {
            let mut inner = self.inner.lock().unwrap();
            inner.seen_hashes.remember(redacted_fp.clone());
        }

        match write_clipboard_image(&redacted) {
            Ok(new_seq) => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.last_seq = Some(new_seq);
                    inner.last_pair = Some(LastRedactionPair {
                        original: img,
                        original_fp: fp,
                        redacted,
                        redacted_fp,
                        showing_original: false,
                        managed_seq: new_seq,
                    });
                    inner.stats.redacted += 1;
                }
                if cfg.beep_on_redact {
                    play_notify_beep();
                }
                WatchOutcome::Redacted {
                    count: dets.len(),
                    inference_ms: ms,
                }
            }
            Err(err) => {
                let mut inner = self.inner.lock().unwrap();
                inner.stats.errors += 1;
                WatchOutcome::Error(format!("Clipboard write failed: {err}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn test_seen_ring_bounded_eviction() {
        let mut ring = SeenRing::new(4);
        for i in 0..6 {
            ring.remember(format!("hash-{i}"));
        }
        assert!(!ring.contains("hash-0"));
        assert!(!ring.contains("hash-1"));
        assert!(ring.contains("hash-2"));
        assert!(ring.contains("hash-5"));
    }

    #[test]
    fn test_image_fingerprint_sensitivity() {
        let mut img1 = RgbImage::from_pixel(32, 32, Rgb([10, 20, 30]));
        let img2 = img1.clone();
        assert_eq!(image_fingerprint(&img1), image_fingerprint(&img2));

        img1.put_pixel(15, 15, Rgb([11, 20, 30]));
        assert_ne!(image_fingerprint(&img1), image_fingerprint(&img2));
    }

    #[test]
    fn test_pause_resume_and_config_sanitization() {
        let manifest = crate::manifest::load_manifest().unwrap();
        let dirty_cfg = AppConfig {
            strength: 999,
            pad: 100,
            conf_thresh: 0.01,
            min_size: 2,
            categories: vec!["chat_sidebar".to_string(), "invalid_cat".to_string()],
            selected_model: " ".to_string(),
            ..AppConfig::default()
        };
        let clean = dirty_cfg.sanitized();
        assert_eq!(clean.strength, 40);
        assert_eq!(clean.pad, 24);
        assert!((clean.conf_thresh - 0.15).abs() < 1e-6);
        assert_eq!(clean.min_size, 16);
        assert_eq!(clean.categories, vec!["chat_sidebar".to_string()]);
        assert_eq!(clean.selected_model, "v6_s");

        let state = AppState::new(manifest, clean);
        assert!(!state.snapshot().paused);
        assert!(state.toggle_pause());
        match state.handle_clipboard_update(123456) {
            WatchOutcome::Ignored => {}
            other => panic!("Expected Ignored while paused, got {other:?}"),
        }
        assert!(!state.toggle_pause());
        assert_eq!(state.snapshot().stats.checked, 0);
    }

    #[test]
    fn test_last_pair_toggle_state_transitions() {
        let manifest = crate::manifest::load_manifest().unwrap();
        let state = AppState::new(manifest, AppConfig::default());

        let orig = RgbImage::from_pixel(16, 16, Rgb([200, 10, 10]));
        let red = RgbImage::from_pixel(16, 16, Rgb([32, 34, 38]));
        {
            let mut inner = state.inner.lock().unwrap();
            inner.last_pair = Some(LastRedactionPair {
                original_fp: image_fingerprint(&orig),
                redacted_fp: image_fingerprint(&red),
                original: orig,
                redacted: red,
                showing_original: false,
                managed_seq: 999999,
            });
        }

        // Initially showing redacted
        let snap0 = state.snapshot();
        assert!(snap0.has_last_original);
        assert!(!snap0.last_showing_original);

        // When require_active_clipboard=true and clipboard seq doesn't match managed_seq, no-op!
        assert_eq!(state.toggle_last_redaction(true).unwrap(), None);
        assert!(!state.snapshot().last_showing_original);
    }
}
