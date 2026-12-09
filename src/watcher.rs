use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use image::{imageops, GenericImage, ImageFormat, RgbImage};
use sha2::{Digest, Sha256};

use crate::clipboard::{
    encode_png_bytes, finish_clipboard_inflight, get_clipboard_sequence, play_notify_beep,
    read_clipboard_image_with_png, set_paste_guard_enabled, trim_process_memory,
    write_clipboard_image_with_png, HotkeyStatus,
};
use crate::config::{save_config, AppConfig};
use crate::detector::{
    letterbox, merge_ensemble_detections, merge_horizontal_tab_strips, redact_image_in_place,
    DetectOptions, Detection, UIPrivacyDetector,
};
use crate::manifest::{cached_ort_mmap_path, DownloadProgress, ModelEntry, ModelManifest};

const MAX_SEEN_HASHES: usize = 32;
/// Up to ~4.5 MP (1080p, 1440p, 2560x1600 -> <=13.5 MB RGB), keep `RgbImage` live across
/// inference to skip redundant PNG encode/re-decode on the critical paste path.
/// Above this (e.g. 4K 3840x2160 = 8.3 MP / 25 MB), drop before `session.run()` to stay <100 MB.
const INLINE_IMG_MAX_PIXELS: u64 = 4_500_000;

struct InFlightGuard {
    seq: u32,
    finished: bool,
}

impl InFlightGuard {
    fn new(seq: u32) -> Self {
        Self {
            seq,
            finished: false,
        }
    }

    fn finish(&mut self) {
        if !self.finished {
            self.finished = true;
            finish_clipboard_inflight(self.seq);
        }
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.finish();
    }
}

fn capture_unredacted_patches(
    img: &RgbImage,
    dets: &[Detection],
    pad: u32,
) -> Vec<(u32, u32, RgbImage)> {
    let (w, h) = img.dimensions();
    let w_i = w as i32;
    let h_i = h as i32;
    let pad_i = pad as i32;
    dets.iter()
        .filter_map(|d| {
            let [bx1, by1, bx2, by2] = d.bbox;
            let x1 = (bx1 - pad_i).clamp(0, w_i) as u32;
            let y1 = (by1 - pad_i).clamp(0, h_i) as u32;
            let x2 = (bx2 + pad_i).clamp(0, w_i) as u32;
            let y2 = (by2 + pad_i).clamp(0, h_i) as u32;
            if x2 > x1 && y2 > y1 {
                Some((
                    x1,
                    y1,
                    imageops::crop_imm(img, x1, y1, x2 - x1, y2 - y1).to_image(),
                ))
            } else {
                None
            }
        })
        .collect()
}

fn restore_unredacted_patches(img: &mut RgbImage, patches: Vec<(u32, u32, RgbImage)>) {
    for (x1, y1, patch) in patches {
        let _ = img.copy_from(&patch, x1, y1);
    }
}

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
    pub is_elevated: bool,
    /// True once a SHA-256 verified model file is ready (either hot-loaded or in low-RAM standby).
    pub model_ready: bool,
    /// True while the ONNX session is actively loaded in memory.
    pub detector_loaded: bool,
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
    Clean { woke_detector: bool },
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

/// Compact PNG-compressed undo/redo screenshot pair (~0.3-1.2 MB instead of ~25-50 MB raw RGB).
struct LastRedactionPair {
    original_png: Vec<u8>,
    original_fp: String,
    redacted_png: Vec<u8>,
    redacted_fp: String,
    showing_original: bool,
    managed_seq: u32,
}

struct RuntimeInner {
    config: AppConfig,
    paused: bool,
    verified_models: Vec<(String, PathBuf)>,
    detector_loaded: bool,
    active_provider: String,
    last_infer_at: Option<Instant>,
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
    detectors: Mutex<Vec<UIPrivacyDetector>>,
    inner: Mutex<RuntimeInner>,
}

impl AppState {
    pub fn new(manifest: ModelManifest, config: AppConfig) -> Self {
        let initial_seq = get_clipboard_sequence();
        Self {
            manifest,
            detectors: Mutex::new(Vec::new()),
            inner: Mutex::new(RuntimeInner {
                config,
                paused: false,
                verified_models: Vec::new(),
                detector_loaded: false,
                active_provider: crate::i18n::tr().provider_standby.to_string(),
                last_infer_at: None,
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

    /// Register SHA-256 verified ensemble models. When `preload == false` (idle sleep enabled),
    /// pre-builds `.opt2.ort` caches once and stays at ~0.6 MB standby until first screenshot arrives.
    pub fn register_verified_models(
        &self,
        verified: Vec<(String, PathBuf)>,
        prefer_directml: bool,
        preload: bool,
    ) -> Result<String> {
        if verified.is_empty() {
            return Err(anyhow!("No verified models provided"));
        }

        // Pre-generate memory-mapped .ort caches once in the background for CPU mode
        if !prefer_directml {
            for (_, path_buf) in &verified {
                let ort_cache = cached_ort_mmap_path(path_buf);
                let _ = UIPrivacyDetector::ensure_ort_mmap_cache(path_buf, &ort_cache);
            }
        }

        let primary_id = verified[0].0.clone();

        if preload {
            let mut loaded = Vec::with_capacity(verified.len());
            for (_, path_buf) in &verified {
                let ort_cache = cached_ort_mmap_path(path_buf);
                loaded.push(UIPrivacyDetector::load_with_ort_cache(
                    path_buf,
                    Some(&ort_cache),
                    prefer_directml,
                )?);
            }
            let provider = loaded
                .first()
                .map(|d| d.provider_name.clone())
                .unwrap_or_else(|| "CPU".to_string());
            {
                let mut det_guard = self
                    .detectors
                    .lock()
                    .map_err(|_| anyhow!("detector lock poisoned"))?;
                *det_guard = loaded;
            }
            if let Ok(mut inner) = self.inner.lock() {
                inner.verified_models = verified;
                inner.detector_loaded = true;
                inner.active_provider = provider.clone();
                inner.last_infer_at = Some(Instant::now());
                inner.status_error = None;
                inner.download_message = None;
                inner.config.selected_model = primary_id;
                let paused = inner.paused;
                let _ = save_config(&inner.config);
                set_paste_guard_enabled(!paused);
            }
            Ok(provider)
        } else {
            {
                let mut det_guard = self
                    .detectors
                    .lock()
                    .map_err(|_| anyhow!("detector lock poisoned"))?;
                det_guard.clear();
            }
            if let Ok(mut inner) = self.inner.lock() {
                inner.verified_models = verified;
                inner.detector_loaded = false;
                inner.active_provider = if prefer_directml {
                    format!("DirectML {}", crate::i18n::tr().provider_standby)
                } else {
                    format!("CPU {}", crate::i18n::tr().provider_standby)
                };
                inner.last_infer_at = None;
                inner.status_error = None;
                inner.download_message = None;
                inner.config.selected_model = primary_id;
                let paused = inner.paused;
                let _ = save_config(&inner.config);
                set_paste_guard_enabled(!paused);
            }
            trim_process_memory();
            Ok("Standby".to_string())
        }
    }

    /// Release ONNX sessions & trim process working set if idle longer than `idle_unload_secs`.
    pub fn unload_if_idle(&self) -> bool {
        let should_unload = {
            let inner = self.inner.lock().unwrap();
            if !inner.detector_loaded || inner.config.idle_unload_secs == 0 {
                false
            } else {
                inner
                    .last_infer_at
                    .map(|t| t.elapsed() >= Duration::from_secs(inner.config.idle_unload_secs))
                    .unwrap_or(true)
            }
        };

        if !should_unload {
            return false;
        }

        // Acquire detector lock only if idle (never block active inference)
        if let Ok(mut det_guard) = self.detectors.try_lock() {
            if !det_guard.is_empty() {
                det_guard.clear();
                drop(det_guard);
                if let Ok(mut inner) = self.inner.lock() {
                    inner.detector_loaded = false;
                    inner.active_provider = if inner.config.use_directml {
                        format!("DirectML {}", crate::i18n::tr().provider_sleeping)
                    } else {
                        format!("CPU {}", crate::i18n::tr().provider_sleeping)
                    };
                }
                trim_process_memory();
                return true;
            }
        }
        false
    }

    pub fn snapshot(&self) -> TraySnapshot {
        let inner = self.inner.lock().unwrap();
        TraySnapshot {
            paused: inner.paused,
            is_elevated: crate::autostart::is_process_elevated(),
            model_ready: !inner.verified_models.is_empty(),
            detector_loaded: inner.detector_loaded,
            active_model_id: inner.verified_models.first().map(|(id, _)| id.clone()),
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
            inner.last_seq = Some(get_clipboard_sequence());
        }
        set_paste_guard_enabled(!inner.paused && !inner.verified_models.is_empty());
        inner.paused
    }

    /// Toggle the last redacted screenshot between unredacted original and redacted version.
    ///
    /// - 1st press: redacted -> original (`Ok(Some(true))`, marked excluded from `Win+V` history if enabled)
    /// - 2nd press: original -> redacted (`Ok(Some(false))`)
    pub fn toggle_last_redaction(&self, require_active_clipboard: bool) -> Result<Option<bool>> {
        let cur_seq = if require_active_clipboard {
            Some(get_clipboard_sequence())
        } else {
            None
        };

        let (target_png, next_showing_original, beep, exclude_hist) = {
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
            let (png, fp) = if next_original {
                (pair.original_png.clone(), pair.original_fp.clone())
            } else {
                (pair.redacted_png.clone(), pair.redacted_fp.clone())
            };
            inner.seen_hashes.remember(fp);
            let exclude_hist = next_original && inner.config.exclude_clipboard_history;
            (png, next_original, inner.config.beep_on_redact, exclude_hist)
        };

        let target_img = image::load_from_memory_with_format(&target_png, ImageFormat::Png)
            .context("Failed to decode cached PNG for undo toggle")?
            .to_rgb8();

        let (new_seq, _) =
            write_clipboard_image_with_png(&target_img, Some(&target_png), exclude_hist)?;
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
        let mut inflight_guard = InFlightGuard::new(seq);

        let (cfg, verified_models) = {
            let mut inner = self.inner.lock().unwrap();
            if inner.paused {
                inner.last_seq = Some(seq);
                return WatchOutcome::Ignored;
            }
            if inner.last_seq == Some(seq) {
                return WatchOutcome::Ignored;
            }
            inner.last_seq = Some(seq);
            (inner.config.clone(), inner.verified_models.clone())
        };

        let (img, raw_png) = match read_clipboard_image_with_png() {
            Ok(Some(v)) => v,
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

        // Balance critical-path paste latency vs 4K <100 MB peak RAM:
        // - <=4.5 MP (1080p/1440p/2560x1600): keep `img` live across inference so we skip
        //   both pre-inference PNG encode (on DIB sources) and post-inference PNG re-decode.
        // - >4.5 MP (4K): keep only compressed PNG and drop full-res RGB before `session.run()`.
        let target_imgsz = self
            .model_entry(&cfg.selected_model)
            .map(|m| m.imgsz)
            .unwrap_or(960);
        let lb = letterbox(&img, target_imgsz);
        let keep_inline = (w as u64).saturating_mul(h as u64) <= INLINE_IMG_MAX_PIXELS;
        let (mut inline_img, mut original_png) = if keep_inline {
            (Some(img), raw_png.unwrap_or_default())
        } else {
            let png = raw_png.unwrap_or_else(|| encode_png_bytes(&img).unwrap_or_default());
            drop(img);
            (None, png)
        };

        let per_model_opts = DetectOptions {
            conf_thresh: cfg.conf_thresh,
            iou_thresh: 0.45,
            categories: Some(cfg.enabled_category_set()),
            class_thresholds: if cfg.class_thresholds.is_empty() {
                None
            } else {
                Some(cfg.class_thresholds.clone())
            },
            merge_strips: false,
        };

        // Lazy-load memory-mapped .ort ensemble sessions on demand if currently unloaded/sleeping
        let mut woke_detector = false;
        let (dets, ms) = {
            let mut det_guard = self.detectors.lock().unwrap();
            if det_guard.is_empty() {
                if verified_models.is_empty() {
                    return WatchOutcome::Ignored;
                }
                let mut loaded = Vec::with_capacity(verified_models.len());
                for (_, model_path) in &verified_models {
                    let ort_cache = cached_ort_mmap_path(model_path);
                    match UIPrivacyDetector::load_with_ort_cache(
                        model_path,
                        Some(&ort_cache),
                        cfg.use_directml,
                    ) {
                        Ok(d) => loaded.push(d),
                        Err(err) => {
                            drop(det_guard);
                            let mut inner = self.inner.lock().unwrap();
                            inner.stats.errors += 1;
                            inner.status_error =
                                Some(format!("{}: {err}", crate::i18n::tr().err_wakeup_failed));
                            return WatchOutcome::Error(format!("Lazy ONNX load failed: {err}"));
                        }
                    }
                }
                let provider = loaded
                    .first()
                    .map(|d| d.provider_name.clone())
                    .unwrap_or_else(|| "CPU".to_string());
                *det_guard = loaded;
                woke_detector = true;
                if let Ok(mut inner) = self.inner.lock() {
                    inner.detector_loaded = true;
                    inner.active_provider = provider;
                    inner.status_error = None;
                }
            }

            let mut all_dets = Vec::new();
            let mut total_ms = 0.0f64;
            for det in det_guard.iter_mut() {
                match det.detect_letterboxed_ref(&lb, w, h, &per_model_opts) {
                    Ok((mut d, m)) => {
                        all_dets.append(&mut d);
                        total_ms += m;
                    }
                    Err(err) => {
                        drop(det_guard);
                        let mut inner = self.inner.lock().unwrap();
                        inner.stats.errors += 1;
                        return WatchOutcome::Error(format!("ONNX inference failed: {err}"));
                    }
                }
            }
            drop(lb);
            let merged = merge_ensemble_detections(all_dets, 0.45, cfg.merge_strips);
            (merged, total_ms)
        };

        if let Ok(mut inner) = self.inner.lock() {
            inner.last_infer_at = Some(Instant::now());
        }

        // Zero-detection passthrough: leave clipboard completely untouched!
        if dets.is_empty() {
            drop(inline_img);
            inflight_guard.finish();
            let mut inner = self.inner.lock().unwrap();
            inner.stats.clean += 1;
            trim_process_memory();
            return WatchOutcome::Clean { woke_detector };
        }

        let mut img = match inline_img.take() {
            Some(existing) => existing,
            None => match image::load_from_memory_with_format(&original_png, ImageFormat::Png) {
                Ok(d) => d.to_rgb8(),
                Err(err) => {
                    let mut inner = self.inner.lock().unwrap();
                    inner.stats.errors += 1;
                    return WatchOutcome::Error(format!(
                        "Failed to decode buffered original PNG: {err}"
                    ));
                }
            },
        };

        // If clipboard only had CF_DIB (no raw PNG), save only the tiny unredacted box crops
        // so we can defer full `original_png` encoding until AFTER writing & replaying `Ctrl+V`.
        let saved_patches = if original_png.is_empty() {
            capture_unredacted_patches(&img, &dets, cfg.pad)
        } else {
            Vec::new()
        };

        redact_image_in_place(&mut img, &dets, cfg.mode, cfg.strength, cfg.pad);
        let redacted_fp = image_fingerprint(&img);

        {
            let mut inner = self.inner.lock().unwrap();
            inner.seen_hashes.remember(redacted_fp.clone());
        }

        match write_clipboard_image_with_png(&img, None, false) {
            Ok((new_seq, redacted_png)) => {
                {
                    let mut inner = self.inner.lock().unwrap();
                    inner.last_seq = Some(new_seq);
                    inner.stats.redacted += 1;
                }
                // Release any deferred `Ctrl+V` IMMEDIATELY once redacted data is on the clipboard,
                // BEFORE encoding the undo original PNG or trimming process memory.
                inflight_guard.finish();

                if original_png.is_empty() && !saved_patches.is_empty() {
                    restore_unredacted_patches(&mut img, saved_patches);
                    original_png = encode_png_bytes(&img).unwrap_or_default();
                }
                drop(img);

                if !original_png.is_empty() && !redacted_png.is_empty() {
                    let mut inner = self.inner.lock().unwrap();
                    inner.last_pair = Some(LastRedactionPair {
                        original_png,
                        original_fp: fp,
                        redacted_png,
                        redacted_fp,
                        showing_original: false,
                        managed_seq: new_seq,
                    });
                }
                trim_process_memory();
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
        let mut dirty_class_thresholds = std::collections::HashMap::new();
        dirty_class_thresholds.insert("browser_tabs".to_string(), 0.38);
        dirty_class_thresholds.insert("chat_sidebar".to_string(), 0.99);
        dirty_class_thresholds.insert("unknown_class".to_string(), 0.40);

        let dirty_cfg = AppConfig {
            strength: 999,
            pad: 100,
            conf_thresh: 0.01,
            class_thresholds: dirty_class_thresholds,
            min_size: 2,
            categories: vec!["chat_sidebar".to_string(), "invalid_cat".to_string()],
            selected_model: " ".to_string(),
            ..AppConfig::default()
        };
        let clean = dirty_cfg.sanitized();
        assert_eq!(clean.strength, 40);
        assert_eq!(clean.pad, 24);
        assert!((clean.conf_thresh - 0.15).abs() < 1e-6);
        assert_eq!(clean.class_thresholds.len(), 2);
        assert!((clean.class_thresholds["browser_tabs"] - 0.38).abs() < 1e-6);
        assert!((clean.class_thresholds["chat_sidebar"] - 0.90).abs() < 1e-6);
        assert_eq!(clean.min_size, 16);
        assert_eq!(clean.categories, vec!["chat_sidebar".to_string()]);
        assert_eq!(clean.selected_model, "v6_s_int8");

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
                original_png: encode_png_bytes(&orig).unwrap(),
                redacted_png: encode_png_bytes(&red).unwrap(),
                showing_original: false,
                managed_seq: 999999,
            });
        }

        let snap0 = state.snapshot();
        assert!(snap0.has_last_original);
        assert!(!snap0.last_showing_original);

        assert_eq!(state.toggle_last_redaction(true).unwrap(), None);
        assert!(!state.snapshot().last_showing_original);
    }

    #[test]
    fn test_patch_capture_and_restore_roundtrip() {
        let mut img = RgbImage::new(160, 120);
        for y in 0..120u32 {
            for x in 0..160u32 {
                img.put_pixel(x, y, Rgb([(x * 7 % 256) as u8, (y * 11 % 256) as u8, ((x + y * 3) % 256) as u8]));
            }
        }
        let orig = img.clone();
        let dets = vec![
            Detection {
                class_id: 3,
                category: "browser_tabs".to_string(),
                confidence: 0.92,
                bbox: [0, 10, 150, 42],
            },
            Detection {
                class_id: 3,
                category: "browser_tabs".to_string(),
                confidence: 0.94,
                bbox: [0, 35, 48, 118],
            },
        ];

        for mode in [
            crate::detector::RedactionMode::Blur,
            crate::detector::RedactionMode::Mosaic,
            crate::detector::RedactionMode::Solid,
        ] {
            let mut work = orig.clone();
            let patches = capture_unredacted_patches(&work, &dets, 4);
            redact_image_in_place(&mut work, &dets, mode, 16, 4);
            assert_ne!(work.as_raw(), orig.as_raw(), "{mode:?} must modify image");
            restore_unredacted_patches(&mut work, patches);
            assert_eq!(
                work.as_raw(),
                orig.as_raw(),
                "{mode:?} restore must be bit-for-bit identical to original"
            );
        }
    }
}
