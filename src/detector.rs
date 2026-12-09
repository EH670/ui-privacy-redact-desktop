use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

use anyhow::{anyhow, Context, Result};
use image::imageops::{self, FilterType};
use image::{GenericImage, Rgb, RgbImage};
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::{Tensor, TensorRef, ValueType};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RedactionMode {
    Blur,
    Mosaic,
    Solid,
}

impl Default for RedactionMode {
    fn default() -> Self {
        Self::Blur
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PrivacyClassMeta {
    pub id: usize,
    pub name: String,
    pub color: String,
}

pub const PRIVACY_CLASSES: &[(usize, &str, &str)] = &[
    (0, "chat_sidebar", "#ff5656"),
    (1, "contact_list", "#40baff"),
    (2, "project_tree", "#52d68a"),
    (3, "browser_tabs", "#ffc43d"),
];

pub fn class_name_by_id(id: usize) -> Option<&'static str> {
    PRIVACY_CLASSES
        .iter()
        .find(|(cid, _, _)| *cid == id)
        .map(|(_, name, _)| *name)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Detection {
    pub class_id: usize,
    pub category: String,
    pub confidence: f32,
    /// `[x1, y1, x2, y2]` in original image pixel coordinates.
    pub bbox: [i32; 4],
}

#[derive(Debug, Clone)]
pub struct DetectOptions {
    pub conf_thresh: f32,
    pub iou_thresh: f32,
    pub categories: Option<HashSet<String>>,
    pub class_thresholds: Option<HashMap<String, f32>>,
    pub merge_strips: bool,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self {
            conf_thresh: 0.50,
            iou_thresh: 0.45,
            categories: None,
            class_thresholds: None,
            merge_strips: true,
        }
    }
}

/// Round half to even to match Python's `round()` behavior exactly.
#[inline]
fn round_half_even(v: f64) -> i32 {
    let floor = v.floor();
    let frac = v - floor;
    if (frac - 0.5).abs() < 1e-12 {
        let f_int = floor as i64;
        if f_int % 2 == 0 {
            f_int as i32
        } else {
            (f_int + 1) as i32
        }
    } else {
        v.round() as i32
    }
}

#[inline]
fn round4(v: f32) -> f32 {
    ((v as f64) * 10_000.0).round() as f32 / 10_000.0
}

pub struct LetterboxResult {
    pub tensor_data: Vec<f32>,
    pub target: u32,
    pub scale: f64,
    pub pad_w: f64,
    pub pad_h: f64,
}

/// Exact letterbox preprocessing matching `sdk/detector.py::_letterbox`.
pub fn letterbox(img: &RgbImage, target: u32) -> LetterboxResult {
    let (w, h) = img.dimensions();
    let target_f = target as f64;
    let scale = (target_f / w as f64).min(target_f / h as f64);
    let nw = round_half_even(w as f64 * scale).max(1) as u32;
    let nh = round_half_even(h as f64 * scale).max(1) as u32;

    let resized = imageops::resize(img, nw, nh, FilterType::Triangle);

    let pad_w = (target_f - nw as f64) / 2.0;
    let pad_h = (target_f - nh as f64) / 2.0;
    let offset_x = round_half_even(pad_w - 0.1).max(0) as u32;
    let offset_y = round_half_even(pad_h - 0.1).max(0) as u32;

    let area = (target as usize) * (target as usize);
    let pad_val = 114.0_f32 / 255.0_f32;
    let mut tensor_data = vec![pad_val; 3 * area];

    let target_u = target as usize;
    let inv_255 = 1.0_f32 / 255.0_f32;
    let raw = resized.as_raw();

    for y in 0..nh as usize {
        let dy = offset_y as usize + y;
        if dy >= target_u {
            continue;
        }
        let dst_row_base = dy * target_u + offset_x as usize;
        let src_row_base = y * (nw as usize) * 3;
        for x in 0..nw as usize {
            if offset_x as usize + x >= target_u {
                continue;
            }
            let sp = src_row_base + x * 3;
            let idx = dst_row_base + x;
            tensor_data[idx] = raw[sp] as f32 * inv_255;
            tensor_data[area + idx] = raw[sp + 1] as f32 * inv_255;
            tensor_data[2 * area + idx] = raw[sp + 2] as f32 * inv_255;
        }
    }

    LetterboxResult {
        tensor_data,
        target,
        scale,
        pad_w,
        pad_h,
    }
}

/// Class-agnostic NMS matching `sdk/detector.py::_nms`.
pub fn nms(boxes: &[[f32; 4]], scores: &[f32], iou_thresh: f32) -> Vec<usize> {
    if boxes.is_empty() {
        return Vec::new();
    }
    let areas: Vec<f32> = boxes
        .iter()
        .map(|b| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0))
        .collect();

    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));

    let mut keep = Vec::new();
    while !order.is_empty() {
        let i = order[0];
        keep.push(i);
        if order.len() == 1 {
            break;
        }
        let bi = boxes[i];
        let area_i = areas[i];

        let mut next_order = Vec::with_capacity(order.len() - 1);
        for &j in &order[1..] {
            let bj = boxes[j];
            let xx1 = bi[0].max(bj[0]);
            let yy1 = bi[1].max(bj[1]);
            let xx2 = bi[2].min(bj[2]);
            let yy2 = bi[3].min(bj[3]);
            let inter = (xx2 - xx1).max(0.0) * (yy2 - yy1).max(0.0);
            let iou = inter / (area_i + areas[j] - inter + 1e-6);
            if iou <= iou_thresh {
                next_order.push(j);
            }
        }
        order = next_order;
    }
    keep
}

/// Merge fragmented horizontal `browser_tabs` strips matching `sdk/detector.py::merge_horizontal_tab_strips`.
pub fn merge_horizontal_tab_strips(
    detections: Vec<Detection>,
    max_strip_height: i32,
    max_x_gap: i32,
    min_y_overlap_ratio: f64,
) -> Vec<Detection> {
    let mut strips = Vec::new();
    let mut others = Vec::new();

    for d in detections.iter() {
        let [x1, y1, x2, y2] = d.bbox;
        let w = x2 - x1;
        let h = y2 - y1;
        if d.category == "browser_tabs" && h <= max_strip_height && (w as f64) >= (h as f64) * 2.5 {
            strips.push(d.clone());
        } else {
            others.push(d.clone());
        }
    }

    if strips.len() <= 1 {
        return detections;
    }

    strips.sort_by_key(|d| (d.bbox[1], d.bbox[0]));
    let mut merged: Vec<Detection> = Vec::new();

    for cur in strips {
        let [cx1, cy1, cx2, cy2] = cur.bbox;
        let ch = (cy2 - cy1).max(1);
        let mut placed = false;

        for m in &mut merged {
            let [mx1, my1, mx2, my2] = m.bbox;
            let mh = (my2 - my1).max(1);
            let y_inter = (cy2.min(my2) - cy1.max(my1)).max(0);
            let y_ratio = y_inter as f64 / (ch.min(mh) as f64);
            let x_gap = (cx1 - mx2).max(mx1 - cx2).max(0);
            if y_ratio >= min_y_overlap_ratio && x_gap <= max_x_gap {
                m.confidence = round4(m.confidence.max(cur.confidence));
                m.bbox = [mx1.min(cx1), my1.min(cy1), mx2.max(cx2), my2.max(cy2)];
                placed = true;
                break;
            }
        }
        if !placed {
            merged.push(cur);
        }
    }

    let mut result = others;
    result.extend(merged);
    result.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    result
}

fn shared_ort_env() -> Result<&'static Environment> {
    static ENV: OnceLock<Environment> = OnceLock::new();
    if let Some(env) = ENV.get() {
        return Ok(env);
    }
    let created = ort::init()
        .with_name("ui-privacy-redact-desktop")
        .build()
        .map_err(|e| anyhow!("Failed to initialize ONNX Runtime environment: {e}"))?;
    let _ = ENV.set(created);
    ENV.get()
        .ok_or_else(|| anyhow!("ONNX Runtime environment initialization race"))
}

pub struct UIPrivacyDetector {
    pub model_path: PathBuf,
    pub input_name: String,
    pub imgsz: u32,
    pub provider_name: String,
    session: Session,
}

impl UIPrivacyDetector {
    pub fn load(model_path: impl AsRef<Path>, prefer_directml: bool) -> Result<Self> {
        Self::load_with_ort_cache(model_path, None, prefer_directml)
    }

    /// Load model using DirectML (if requested and available) or low-memory CPU.
    /// When `ort_cache_path` is provided in CPU mode, uses ONNX Runtime's official memory-mapped
    /// `.ort` FlatBuffers format (~4 MB load delta, ~25 ms cold wake-up, <100 MB peak on `v6_n`).
    pub fn load_with_ort_cache(
        model_path: impl AsRef<Path>,
        ort_cache_path: Option<&Path>,
        prefer_directml: bool,
    ) -> Result<Self> {
        let model_path = model_path.as_ref().to_path_buf();
        if !model_path.is_file() {
            return Err(anyhow!("ONNX model file not found: {}", model_path.display()));
        }
        let env = shared_ort_env()?;

        let (session, provider_name) = if prefer_directml {
            match Self::build_directml_session(env, &model_path) {
                Ok(mut sess) => {
                    if Self::warmup_session(&mut sess).is_ok() {
                        (sess, "DirectML".to_string())
                    } else {
                        let cpu_sess = Self::build_cpu_session_auto(env, &model_path, ort_cache_path)?;
                        (cpu_sess, "CPU".to_string())
                    }
                }
                Err(_) => {
                    let cpu_sess = Self::build_cpu_session_auto(env, &model_path, ort_cache_path)?;
                    (cpu_sess, "CPU".to_string())
                }
            }
        } else {
            let cpu_sess = Self::build_cpu_session_auto(env, &model_path, ort_cache_path)?;
            (cpu_sess, "CPU".to_string())
        };

        let (input_name, imgsz) = Self::inspect_input(&session);
        Ok(Self {
            model_path,
            input_name,
            imgsz,
            provider_name,
            session,
        })
    }

    /// One-time conversion of a verified `.onnx` file to Level2-optimized `.ort` FlatBuffers format
    /// so subsequent loads can mmap weights directly from disk without private heap copies.
    pub fn ensure_ort_mmap_cache(onnx_path: &Path, ort_cache_path: &Path) -> Result<()> {
        if ort_cache_path.is_file() {
            let valid_mtime = match (
                std::fs::metadata(onnx_path).and_then(|m| m.modified()),
                std::fs::metadata(ort_cache_path).and_then(|m| m.modified()),
            ) {
                (Ok(src_t), Ok(dst_t)) => dst_t >= src_t,
                _ => true,
            };
            if valid_mtime {
                return Ok(());
            }
        }

        if let Some(parent) = ort_cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp_ort = ort_cache_path.with_extension("ort.tmp");
        let _ = std::fs::remove_file(&tmp_ort);

        let env = shared_ort_env()?;
        {
            use ort::ep::{self, ExecutionProvider};
            let mut builder = Session::builder(env)
                .map_err(|e| anyhow!("Session::builder failed: {e}"))?
                .with_optimization_level(GraphOptimizationLevel::Level2)
                .map_err(|e| anyhow!("with_optimization_level failed: {e}"))?
                .with_intra_threads(2)
                .map_err(|e| anyhow!("with_intra_threads failed: {e}"))?
                .with_inter_threads(1)
                .map_err(|e| anyhow!("with_inter_threads failed: {e}"))?
                .with_memory_pattern(false)
                .map_err(|e| anyhow!("with_memory_pattern failed: {e}"))?
                .with_prepacking(false)
                .map_err(|e| anyhow!("with_prepacking failed: {e}"))?
                .with_config_entry("session.save_model_format", "ORT")
                .map_err(|e| anyhow!("save_model_format failed: {e}"))?
                .with_optimized_model_path(&tmp_ort)
                .map_err(|e| anyhow!("with_optimized_model_path failed: {e}"))?;
            ep::CPU::default()
                .with_arena_allocator(false)
                .register(&mut builder)
                .map_err(|e| anyhow!("CPU EP registration failed: {e}"))?;
            let _sess = builder
                .commit_from_file(onnx_path)
                .map_err(|e| anyhow!("ORT cache conversion failed: {e}"))?;
        }

        if tmp_ort.is_file() {
            if ort_cache_path.exists() {
                let _ = std::fs::remove_file(ort_cache_path);
            }
            std::fs::rename(&tmp_ort, ort_cache_path)?;
        }
        Ok(())
    }

    fn build_cpu_session_auto(
        env: &Environment,
        onnx_path: &Path,
        ort_cache_path: Option<&Path>,
    ) -> Result<Session> {
        if let Some(ort_path) = ort_cache_path {
            if Self::ensure_ort_mmap_cache(onnx_path, ort_path).is_ok() && ort_path.is_file() {
                if let Ok(sess) = Self::build_cpu_mmap_ort_session(env, ort_path) {
                    return Ok(sess);
                }
                // Stale or incompatible .ort file: remove and fall back cleanly to .onnx
                let _ = std::fs::remove_file(ort_path);
            }
        }
        Self::build_cpu_session(env, onnx_path)
    }

    fn build_cpu_mmap_ort_session(env: &Environment, ort_path: &Path) -> Result<Session> {
        use ort::ep::{self, ExecutionProvider};

        let threads = std::env::var("ORT_LOWMEM_THREADS")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get().clamp(1, 4))
                    .unwrap_or(4)
            });

        let mut builder = Session::builder(env)
            .map_err(|e| anyhow!("Session::builder failed: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Disable)
            .map_err(|e| anyhow!("with_optimization_level failed: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| anyhow!("with_intra_threads failed: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow!("with_inter_threads failed: {e}"))?
            .with_parallel_execution(false)
            .map_err(|e| anyhow!("with_parallel_execution failed: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("with_memory_pattern failed: {e}"))?
            .with_prepacking(false)
            .map_err(|e| anyhow!("with_prepacking failed: {e}"))?
            .with_intra_op_spinning(false)
            .map_err(|e| anyhow!("with_intra_op_spinning failed: {e}"))?
            .with_config_entry("session.load_model_format", "ORT")
            .map_err(|e| anyhow!("load_model_format failed: {e}"))?
            .with_config_entry("session.use_memory_mapped_ort_model", "1")
            .map_err(|e| anyhow!("use_memory_mapped_ort_model failed: {e}"))?
            .with_config_entry("session.use_ort_model_bytes_directly", "1")
            .map_err(|e| anyhow!("use_ort_model_bytes_directly failed: {e}"))?
            .with_config_entry("session.use_ort_model_bytes_for_initializers", "1")
            .map_err(|e| anyhow!("use_ort_model_bytes_for_initializers failed: {e}"))?;

        ep::CPU::default()
            .with_arena_allocator(false)
            .register(&mut builder)
            .map_err(|e| anyhow!("CPU EP registration failed: {e}"))?;

        builder
            .commit_from_file(ort_path)
            .map_err(|e| anyhow!("CPU mmap .ort commit_from_file failed: {e}"))
    }

    #[cfg(feature = "directml")]
    fn build_directml_session(env: &Environment, model_path: &Path) -> Result<Session> {
        use ort::ep::{self, ExecutionProvider};

        let mut builder = Session::builder(env)
            .map_err(|e| anyhow!("Session::builder failed: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| anyhow!("with_optimization_level failed: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("with_memory_pattern failed: {e}"))?
            .with_parallel_execution(false)
            .map_err(|e| anyhow!("with_parallel_execution failed: {e}"))?;

        ep::DirectML::default()
            .register(&mut builder)
            .map_err(|e| anyhow!("DirectML EP registration failed: {e}"))?;

        builder
            .commit_from_file(model_path)
            .map_err(|e| anyhow!("DirectML commit_from_file failed: {e}"))
    }

    #[cfg(not(feature = "directml"))]
    fn build_directml_session(_env: &Environment, _model_path: &Path) -> Result<Session> {
        Err(anyhow!("DirectML feature disabled"))
    }

    fn build_cpu_session(env: &Environment, model_path: &Path) -> Result<Session> {
        use ort::ep::{self, ExecutionProvider};

        let threads = std::env::var("ORT_LOWMEM_THREADS")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map(|n| n.get().clamp(1, 4))
                    .unwrap_or(4)
            });

        // Low-memory CPU tuning:
        // - Level2 (Extended) runs Conv+BN/Add fusions without Level3's NCHWc layout buffer overhead (-11 MB)
        // - DisableCpuMemArena + memory_pattern(false) prevents BFC power-of-2 bucket hoarding (-60 MB)
        // - prepacking(false) + device_allocated_initializers avoids duplicating weight copies
        let mut builder = Session::builder(env)
            .map_err(|e| anyhow!("Session::builder failed: {e}"))?
            .with_optimization_level(GraphOptimizationLevel::Level2)
            .map_err(|e| anyhow!("with_optimization_level failed: {e}"))?
            .with_intra_threads(threads)
            .map_err(|e| anyhow!("with_intra_threads failed: {e}"))?
            .with_inter_threads(1)
            .map_err(|e| anyhow!("with_inter_threads failed: {e}"))?
            .with_parallel_execution(false)
            .map_err(|e| anyhow!("with_parallel_execution failed: {e}"))?
            .with_memory_pattern(false)
            .map_err(|e| anyhow!("with_memory_pattern failed: {e}"))?
            .with_prepacking(false)
            .map_err(|e| anyhow!("with_prepacking failed: {e}"))?
            .with_device_allocated_initializers()
            .map_err(|e| anyhow!("with_device_allocated_initializers failed: {e}"))?
            .with_intra_op_spinning(false)
            .map_err(|e| anyhow!("with_intra_op_spinning failed: {e}"))?;

        ep::CPU::default()
            .with_arena_allocator(false)
            .register(&mut builder)
            .map_err(|e| anyhow!("CPU EP registration failed: {e}"))?;

        builder
            .commit_from_file(model_path)
            .map_err(|e| anyhow!("CPU commit_from_file failed: {e}"))
    }

    fn inspect_input(session: &Session) -> (String, u32) {
        if let Some(inp) = session.inputs().first() {
            let name = inp.name().to_string();
            let imgsz = match inp.dtype() {
                ValueType::Tensor { shape, .. } if shape.len() >= 4 && shape[2] > 0 => {
                    shape[2] as u32
                }
                _ => 960,
            };
            (name, imgsz)
        } else {
            ("images".to_string(), 960)
        }
    }

    fn warmup_session(session: &mut Session) -> Result<()> {
        let (input_name, imgsz) = Self::inspect_input(session);
        let dummy = vec![0.0_f32; 3 * (imgsz as usize) * (imgsz as usize)];
        let tensor = Tensor::from_array((
            [1usize, 3, imgsz as usize, imgsz as usize],
            dummy.into_boxed_slice(),
        ))
        .map_err(|e| anyhow!("warmup tensor failed: {e}"))?;
        let _outputs = session
            .run(ort::inputs![input_name.as_str() => tensor])
            .map_err(|e| anyhow!("warmup run failed: {e}"))?;
        Ok(())
    }

    pub fn detect(&mut self, img: &RgbImage, opts: &DetectOptions) -> Result<(Vec<Detection>, f64)> {
        let (orig_w, orig_h) = img.dimensions();
        let lb = letterbox(img, self.imgsz);
        self.detect_letterboxed(lb, orig_w, orig_h, opts)
    }

    /// Run detection from a pre-built `LetterboxResult` so the caller can drop the full-resolution
    /// source image BEFORE `session.run()` executes (decoupling image RAM from ONNX activation peak).
    pub fn detect_letterboxed(
        &mut self,
        lb: LetterboxResult,
        orig_w: u32,
        orig_h: u32,
        opts: &DetectOptions,
    ) -> Result<(Vec<Detection>, f64)> {
        self.detect_letterboxed_ref(&lb, orig_w, orig_h, opts)
    }

    /// Zero-copy borrowed-tensor detection so multiple ensemble models share a single 10.5 MB letterbox buffer.
    pub fn detect_letterboxed_ref(
        &mut self,
        lb: &LetterboxResult,
        orig_w: u32,
        orig_h: u32,
        opts: &DetectOptions,
    ) -> Result<(Vec<Detection>, f64)> {
        let mut eff_thresholds: HashMap<&str, f32> = PRIVACY_CLASSES
            .iter()
            .map(|(_, name, _)| (*name, opts.conf_thresh))
            .collect();
        if let Some(custom) = &opts.class_thresholds {
            for (k, &v) in custom {
                if let Some(slot) = eff_thresholds.get_mut(k.as_str()) {
                    *slot = v;
                }
            }
        }
        let min_thresh = eff_thresholds
            .values()
            .copied()
            .fold(opts.conf_thresh, f32::min);

        let t0 = Instant::now();
        let scale = lb.scale;
        let pad_w = lb.pad_w;
        let pad_h = lb.pad_h;
        let target = lb.target as usize;
        let tensor = TensorRef::from_array_view(([1usize, 3, target, target], lb.tensor_data.as_slice()))
            .map_err(|e| anyhow!("Failed to build input tensor view: {e}"))?;

        let (dims, raw_vec) = {
            let outputs = self
                .session
                .run(ort::inputs![self.input_name.as_str() => tensor])
                .map_err(|e| anyhow!("ONNX inference failed: {e}"))?;
            let (shape, data) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| anyhow!("Failed to extract output tensor: {e}"))?;
            let dims: Vec<usize> = shape.iter().map(|&d| d.max(0) as usize).collect();
            (dims, data.to_vec())
        };

        let elapsed_ms = (t0.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;

        let dets = decode_output(
            &dims,
            &raw_vec,
            orig_w,
            orig_h,
            scale,
            pad_w,
            pad_h,
            min_thresh,
            opts,
            &eff_thresholds,
        )
        .context("Failed to decode YOLO output tensor")?;

        Ok((dets, elapsed_ms))
    }
}

/// Merge detections from multiple complementary models using class-agnostic NMS + optional tab strip merging.
pub fn merge_ensemble_detections(
    all_dets: Vec<Detection>,
    iou_thresh: f32,
    merge_strips: bool,
) -> Vec<Detection> {
    if all_dets.is_empty() {
        return Vec::new();
    }
    let boxes: Vec<[f32; 4]> = all_dets
        .iter()
        .map(|d| [d.bbox[0] as f32, d.bbox[1] as f32, d.bbox[2] as f32, d.bbox[3] as f32])
        .collect();
    let scores: Vec<f32> = all_dets.iter().map(|d| d.confidence).collect();
    let keep = nms(&boxes, &scores, iou_thresh);
    let mut kept: Vec<Detection> = keep.into_iter().map(|i| all_dets[i].clone()).collect();
    if merge_strips {
        kept = merge_horizontal_tab_strips(kept, 130, 120, 0.45);
    }
    kept.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    kept
}

#[allow(clippy::too_many_arguments)]
fn decode_output(
    dims: &[usize],
    data: &[f32],
    orig_w: u32,
    orig_h: u32,
    scale: f64,
    pad_w: f64,
    pad_h: f64,
    min_thresh: f32,
    opts: &DetectOptions,
    eff_thresholds: &HashMap<&str, f32>,
) -> Result<Vec<Detection>> {
    let mut dets = Vec::new();
    let orig_wf = orig_w as f64;
    let orig_hf = orig_h as f64;

    // Case 1: End-to-end / nms=True output: [1, N, 6]
    if dims.len() == 3 && dims[2] == 6 {
        let n = dims[1];
        for i in 0..n {
            let off = i * 6;
            let score = data[off + 4];
            if score < min_thresh {
                continue;
            }
            let cid = data[off + 5].round() as i32;
            if cid < 0 {
                continue;
            }
            let cid = cid as usize;
            let Some(cat) = class_name_by_id(cid) else {
                continue;
            };
            let cat_thresh = eff_thresholds.get(cat).copied().unwrap_or(opts.conf_thresh);
            if score < cat_thresh {
                continue;
            }
            if let Some(cats) = &opts.categories {
                if !cats.contains(cat) {
                    continue;
                }
            }
            let x1 = ((data[off] as f64 - pad_w) / scale).clamp(0.0, orig_wf) as i32;
            let y1 = ((data[off + 1] as f64 - pad_h) / scale).clamp(0.0, orig_hf) as i32;
            let x2 = ((data[off + 2] as f64 - pad_w) / scale).clamp(0.0, orig_wf) as i32;
            let y2 = ((data[off + 3] as f64 - pad_h) / scale).clamp(0.0, orig_hf) as i32;
            if x2 > x1 && y2 > y1 {
                dets.push(Detection {
                    class_id: cid,
                    category: cat.to_string(),
                    confidence: round4(score),
                    bbox: [x1, y1, x2, y2],
                });
            }
        }
        if opts.merge_strips {
            dets = merge_horizontal_tab_strips(dets, 130, 120, 0.45);
        }
        dets.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
        return Ok(dets);
    }

    // Case 2: Standard Ultralytics YOLO11 output: [1, 4 + num_classes, num_anchors]
    if dims.len() != 3 || dims[1] < 5 {
        return Err(anyhow!("Unexpected ONNX output tensor shape: {:?}", dims));
    }
    let num_ch = dims[1];
    let num_anchors = dims[2];
    let num_classes = num_ch - 4;

    let mut cand_boxes: Vec<[f32; 4]> = Vec::new();
    let mut cand_scores: Vec<f32> = Vec::new();
    let mut cand_classes: Vec<usize> = Vec::new();

    for a in 0..num_anchors {
        let mut best_c = 0usize;
        let mut best_s = f32::NEG_INFINITY;
        for c in 0..num_classes {
            let s = data[(4 + c) * num_anchors + a];
            if s > best_s {
                best_s = s;
                best_c = c;
            }
        }
        if best_s < min_thresh {
            continue;
        }
        let cx = data[a];
        let cy = data[num_anchors + a];
        let bw = data[2 * num_anchors + a];
        let bh = data[3 * num_anchors + a];
        cand_boxes.push([
            cx - bw / 2.0,
            cy - bh / 2.0,
            cx + bw / 2.0,
            cy + bh / 2.0,
        ]);
        cand_scores.push(best_s);
        cand_classes.push(best_c);
    }

    if cand_scores.is_empty() {
        return Ok(Vec::new());
    }

    let keep = nms(&cand_boxes, &cand_scores, opts.iou_thresh);
    for j in keep {
        let cid = cand_classes[j];
        let Some(cat) = class_name_by_id(cid) else {
            continue;
        };
        let sc = cand_scores[j];
        let cat_thresh = eff_thresholds.get(cat).copied().unwrap_or(opts.conf_thresh);
        if sc < cat_thresh {
            continue;
        }
        if let Some(cats) = &opts.categories {
            if !cats.contains(cat) {
                continue;
            }
        }
        let b = cand_boxes[j];
        let x1 = ((b[0] as f64 - pad_w) / scale).clamp(0.0, orig_wf) as i32;
        let y1 = ((b[1] as f64 - pad_h) / scale).clamp(0.0, orig_hf) as i32;
        let x2 = ((b[2] as f64 - pad_w) / scale).clamp(0.0, orig_wf) as i32;
        let y2 = ((b[3] as f64 - pad_h) / scale).clamp(0.0, orig_hf) as i32;
        if x2 > x1 && y2 > y1 {
            dets.push(Detection {
                class_id: cid,
                category: cat.to_string(),
                confidence: round4(sc),
                bbox: [x1, y1, x2, y2],
            });
        }
    }

    if opts.merge_strips {
        dets = merge_horizontal_tab_strips(dets, 130, 120, 0.45);
    }
    dets.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    Ok(dets)
}

/// Apply blur / mosaic / solid redaction with outward padding matching `sdk/detector.py::redact_image`.
pub fn redact_image(
    image: &RgbImage,
    detections: &[Detection],
    mode: RedactionMode,
    strength: u32,
    pad: u32,
) -> RgbImage {
    let mut out = image.clone();
    redact_image_in_place(&mut out, detections, mode, strength, pad);
    out
}

pub fn redact_image_in_place(
    out: &mut RgbImage,
    detections: &[Detection],
    mode: RedactionMode,
    strength: u32,
    pad: u32,
) {
    let boxes: Vec<[i32; 4]> = detections.iter().map(|d| d.bbox).collect();
    redact_boxes_in_place(out, &boxes, mode, strength, pad);
}

pub fn redact_boxes(
    image: &RgbImage,
    boxes: &[[i32; 4]],
    mode: RedactionMode,
    strength: u32,
    pad: u32,
) -> RgbImage {
    let mut out = image.clone();
    redact_boxes_in_place(&mut out, boxes, mode, strength, pad);
    out
}

pub fn redact_boxes_in_place(
    out: &mut RgbImage,
    boxes: &[[i32; 4]],
    mode: RedactionMode,
    strength: u32,
    pad: u32,
) {
    let (w, h) = out.dimensions();
    if w == 0 || h == 0 || boxes.is_empty() {
        return;
    }
    let w_i = w as i32;
    let h_i = h as i32;
    let pad_i = pad as i32;

    let rects: Vec<(u32, u32, u32, u32)> = boxes
        .iter()
        .filter_map(|&[bx1, by1, bx2, by2]| {
            let x1 = (bx1 - pad_i).clamp(0, w_i) as u32;
            let y1 = (by1 - pad_i).clamp(0, h_i) as u32;
            let x2 = (bx2 + pad_i).clamp(0, w_i) as u32;
            let y2 = (by2 + pad_i).clamp(0, h_i) as u32;
            (x2 > x1 && y2 > y1).then_some((x1, y1, x2, y2))
        })
        .collect();

    if rects.is_empty() {
        return;
    }

    match mode {
        RedactionMode::Solid => {
            let fill = Rgb([32, 34, 38]);
            for &(x1, y1, x2, y2) in &rects {
                for y in y1..y2 {
                    for x in x1..x2 {
                        out.put_pixel(x, y, fill);
                    }
                }
            }
        }
        RedactionMode::Mosaic => {
            // Global phase-locked seamless mosaic:
            // Every mosaic cell is aligned to global image coordinates `(x / block, y / block)` and
            // averaged once from the unmodified source image, eliminating grid phase seams and
            // double-pixelation wherever multiple detection boxes touch or overlap.
            let block = strength.max(6);
            let mut cell_colors: HashMap<(u32, u32), Rgb<u8>> = HashMap::new();
            for &(x1, y1, x2, y2) in &rects {
                let gx_start = x1 / block;
                let gx_end = (x2 - 1) / block;
                let gy_start = y1 / block;
                let gy_end = (y2 - 1) / block;
                for gy in gy_start..=gy_end {
                    let cy1 = gy * block;
                    let cy2 = (cy1 + block).min(h);
                    for gx in gx_start..=gx_end {
                        cell_colors.entry((gx, gy)).or_insert_with(|| {
                            let cx1 = gx * block;
                            let cx2 = (cx1 + block).min(w);
                            let mut sum_r: u64 = 0;
                            let mut sum_g: u64 = 0;
                            let mut sum_b: u64 = 0;
                            let mut cnt: u64 = 0;
                            for y in cy1..cy2 {
                                for x in cx1..cx2 {
                                    let p = out.get_pixel(x, y).0;
                                    sum_r += p[0] as u64;
                                    sum_g += p[1] as u64;
                                    sum_b += p[2] as u64;
                                    cnt += 1;
                                }
                            }
                            let c = cnt.max(1);
                            Rgb([
                                ((sum_r + c / 2) / c) as u8,
                                ((sum_g + c / 2) / c) as u8,
                                ((sum_b + c / 2) / c) as u8,
                            ])
                        });
                    }
                }
            }
            for &(x1, y1, x2, y2) in &rects {
                for y in y1..y2 {
                    let gy = y / block;
                    for x in x1..x2 {
                        let gx = x / block;
                        if let Some(&color) = cell_colors.get(&(gx, gy)) {
                            out.put_pixel(x, y, color);
                        }
                    }
                }
            }
        }
        RedactionMode::Blur => {
            if strength == 0 {
                return;
            }
            // Seamless read-before-write halo blur:
            // 1. Expand each crop by `halo = 3 * strength` (full 3-pass Gaussian support) and read
            //    from the unmodified `out` BEFORE writing any patch back (prevents double-blurring).
            // 2. Keep only the exact `[x1..x2, y1..y2]` interior of each blurred halo crop.
            // Because neighboring/overlapping boxes sample the exact same unblurred context across
            // shared boundaries, their blurred values match continuously with zero visible seam.
            let halo = (strength.saturating_mul(3)).min(96);
            let mut patches: Vec<(u32, u32, RgbImage)> = Vec::with_capacity(rects.len());
            for &(x1, y1, x2, y2) in &rects {
                let hx1 = x1.saturating_sub(halo);
                let hy1 = y1.saturating_sub(halo);
                let hx2 = x2.saturating_add(halo).min(w);
                let hy2 = y2.saturating_add(halo).min(h);
                let hw = hx2 - hx1;
                let hh = hy2 - hy1;
                let halo_crop = imageops::crop_imm(out, hx1, hy1, hw, hh).to_image();
                let blurred_halo = imageops::fast_blur(&halo_crop, strength as f32);
                let inner = imageops::crop_imm(
                    &blurred_halo,
                    x1 - hx1,
                    y1 - hy1,
                    x2 - x1,
                    y2 - y1,
                )
                .to_image();
                patches.push((x1, y1, inner));
            }
            for (x1, y1, patch) in patches {
                let _ = out.copy_from(&patch, x1, y1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upstream_repo_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("ui-privacy-redact")
    }

    fn box_iou(a: [i32; 4], b: [i32; 4]) -> f64 {
        let ix1 = a[0].max(b[0]);
        let iy1 = a[1].max(b[1]);
        let ix2 = a[2].min(b[2]);
        let iy2 = a[3].min(b[3]);
        let inter = ((ix2 - ix1).max(0) as f64) * ((iy2 - iy1).max(0) as f64);
        let area_a = ((a[2] - a[0]).max(0) as f64) * ((a[3] - a[1]).max(0) as f64);
        let area_b = ((b[2] - b[0]).max(0) as f64) * ((b[3] - b[1]).max(0) as f64);
        inter / (area_a + area_b - inter + 1e-6)
    }

    #[test]
    fn test_merge_horizontal_tab_strips() {
        let dets = vec![
            Detection {
                class_id: 3,
                category: "browser_tabs".to_string(),
                confidence: 0.72,
                bbox: [10, 4, 420, 44],
            },
            Detection {
                class_id: 3,
                category: "browser_tabs".to_string(),
                confidence: 0.88,
                bbox: [480, 6, 1100, 46],
            },
            Detection {
                class_id: 3,
                category: "browser_tabs".to_string(),
                confidence: 0.81,
                bbox: [0, 50, 70, 880],
            },
            Detection {
                class_id: 0,
                category: "chat_sidebar".to_string(),
                confidence: 0.94,
                bbox: [10, 100, 260, 700],
            },
        ];

        let merged = merge_horizontal_tab_strips(dets, 130, 120, 0.45);
        assert_eq!(merged.len(), 3);
        let top_strip = merged
            .iter()
            .find(|d| d.category == "browser_tabs" && d.bbox[2] - d.bbox[0] > 500)
            .expect("merged top strip missing");
        assert_eq!(top_strip.bbox, [10, 4, 1100, 46]);
        assert!((top_strip.confidence - 0.88).abs() < 1e-4);
    }

    #[test]
    fn test_redact_modes_and_padding() {
        let mut img = RgbImage::from_pixel(200, 120, Rgb([200, 180, 160]));
        for y in 20..90 {
            for x in 40..120 {
                let c = if ((x / 4) + (y / 4)) % 2 == 0 {
                    Rgb([250, 20, 20])
                } else {
                    Rgb([20, 20, 250])
                };
                img.put_pixel(x, y, c);
            }
        }
        let dets = vec![Detection {
            class_id: 0,
            category: "chat_sidebar".to_string(),
            confidence: 0.95,
            bbox: [40, 20, 120, 90],
        }];

        let solid = redact_image(&img, &dets, RedactionMode::Solid, 16, 4);
        assert_eq!(*solid.get_pixel(36, 16), Rgb([32, 34, 38]));
        assert_eq!(*solid.get_pixel(123, 93), Rgb([32, 34, 38]));
        assert_eq!(*solid.get_pixel(35, 16), Rgb([200, 180, 160]));

        let mosaic = redact_image(&img, &dets, RedactionMode::Mosaic, 16, 4);
        assert_eq!(*mosaic.get_pixel(10, 10), Rgb([200, 180, 160]));
        assert_ne!(mosaic.get_pixel(60, 50), img.get_pixel(60, 50));

        let blur = redact_image(&img, &dets, RedactionMode::Blur, 16, 4);
        assert_eq!(*blur.get_pixel(10, 10), Rgb([200, 180, 160]));
        let p = blur.get_pixel(80, 55);
        assert!(p[0] > 50 && p[0] < 220 && p[2] > 50 && p[2] < 220);
    }

    #[test]
    fn test_seamless_touching_and_overlapping_redaction() {
        // High-contrast vertical stripe + gradient crossing the boundary y = 80
        let mut img = RgbImage::new(240, 200);
        for y in 0..200u32 {
            for x in 0..240u32 {
                let stripe = if y < 80 { 40u8 } else { 210u8 };
                let gx = ((x * 200) / 240) as u8;
                img.put_pixel(x, y, Rgb([stripe, gx, (255 - stripe / 2)]));
            }
        }
        // L-shaped touching boxes (top bar + left sidebar) AND an overlapping box
        let boxes = [[0, 0, 240, 80], [0, 80, 120, 200], [0, 60, 120, 110]];

        // 1. Seamless Blur: zero step discontinuity across y=59->60, y=79->80, y=109->110
        let blurred = redact_boxes(&img, &boxes, RedactionMode::Blur, 16, 0);
        for seam_y in [60u32, 80u32, 110u32] {
            for x in 10..110u32 {
                let above = blurred.get_pixel(x, seam_y - 1).0;
                let below = blurred.get_pixel(x, seam_y).0;
                for c in 0..3 {
                    let diff = (above[c] as i32 - below[c] as i32).abs();
                    assert!(
                        diff <= 6,
                        "Blur seam detected at ({x},{seam_y}) ch={c}: above={} below={} diff={diff}",
                        above[c],
                        below[c]
                    );
                }
            }
        }

        // 2. Seamless Mosaic: global grid phase-locked (block=16 => y=64..79 share one tile, y=80..95 share next;
        //    use y=72 seam inside tile y=64..80 to verify two touching boxes on y=72 share identical tile color!)
        let touching_mid_tile = [[0, 0, 240, 72], [0, 72, 120, 200]];
        let mosaic = redact_boxes(&img, &touching_mid_tile, RedactionMode::Mosaic, 16, 0);
        for x in 0..120u32 {
            assert_eq!(
                mosaic.get_pixel(x, 71),
                mosaic.get_pixel(x, 72),
                "Mosaic grid misaligned across box seam at x={x}"
            );
        }
    }

    #[test]
    fn test_nms_and_end_to_end_decoder() {
        let boxes = [
            [10.0, 10.0, 110.0, 110.0],
            [15.0, 15.0, 115.0, 115.0],
            [200.0, 200.0, 300.0, 300.0],
        ];
        let scores = [0.9, 0.8, 0.7];
        assert_eq!(nms(&boxes, &scores, 0.45), vec![0, 2]);

        let data: Vec<f32> = vec![
            100.0, 50.0, 300.0, 450.0, 0.91, 0.0,
            50.0, 50.0, 150.0, 150.0, 0.20, 2.0,
        ];
        let opts = DetectOptions::default();
        let eff: HashMap<&str, f32> = PRIVACY_CLASSES
            .iter()
            .map(|(_, name, _)| (*name, opts.conf_thresh))
            .collect();
        let dets = decode_output(&[1, 2, 6], &data, 960, 960, 1.0, 0.0, 0.0, 0.5, &opts, &eff)
            .expect("decode [1, N, 6] failed");
        assert_eq!(dets.len(), 1);
        assert_eq!(dets[0].category, "chat_sidebar");
        assert_eq!(dets[0].bbox, [100, 50, 300, 450]);
    }

    #[test]
    fn test_parity_with_upstream_python_sdk_v6_s() {
        let root = upstream_repo_root();
        let model_path = root.join("models").join("ui_privacy_v6_s.onnx");
        let samples_dir = root.join("web").join("samples");
        if !model_path.is_file() || !samples_dir.is_dir() {
            return;
        }

        let mut detector =
            UIPrivacyDetector::load(&model_path, true).expect("Failed to load ui_privacy_v6_s.onnx");
        assert_eq!(detector.imgsz, 960);
        assert_eq!(detector.input_name, "images");

        let expected: &[(&str, &[(&str, f32, [i32; 4])])] = &[
            (
                "sample_ai_ide.png",
                &[
                    ("chat_sidebar", 0.9452, [7, 190, 261, 754]),
                    ("project_tree", 0.9025, [9, 6, 269, 175]),
                ],
            ),
            (
                "sample_chrome_tabs.png",
                &[("browser_tabs", 0.9645, [3, 0, 1572, 100])],
            ),
            (
                "sample_discord_im.png",
                &[
                    ("contact_list", 0.9720, [1379, 0, 1600, 898]),
                    ("chat_sidebar", 0.9700, [64, 40, 294, 893]),
                    ("browser_tabs", 0.8263, [0, 19, 65, 898]),
                ],
            ),
        ];

        let opts = DetectOptions::default();
        for (filename, exp_dets) in expected {
            let img = image::open(samples_dir.join(filename)).unwrap().to_rgb8();
            let (dets, ms) = detector.detect(&img, &opts).unwrap();
            println!("DirectML {filename}: {ms:.2} ms -> {dets:?}");
            assert_eq!(dets.len(), exp_dets.len());
            for (got, (exp_cat, exp_conf, exp_box)) in dets.iter().zip(exp_dets.iter()) {
                assert_eq!(got.category, *exp_cat);
                assert!((got.confidence - *exp_conf).abs() <= 0.03);
                assert!(box_iou(got.bbox, *exp_box) >= 0.95);
            }
        }

        let mut cpu_detector =
            UIPrivacyDetector::load(&model_path, false).expect("Failed to load CPU session");
        assert_eq!(cpu_detector.provider_name, "CPU");
        let ide_img = image::open(samples_dir.join("sample_ai_ide.png")).unwrap().to_rgb8();
        let (cpu_dets, cpu_ms) = cpu_detector.detect(&ide_img, &opts).unwrap();
        println!("CPU sample_ai_ide.png: {cpu_ms:.2} ms -> {cpu_dets:?}");
        assert_eq!(cpu_dets.len(), 2);

        // Verify memory-mapped .ort cache produces identical detections to .onnx
        let tmp_ort = std::env::temp_dir().join(format!(
            "ui_privacy_test_v6_s_{}.opt2.ort",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp_ort);
        let mut mmap_detector = UIPrivacyDetector::load_with_ort_cache(
            &model_path,
            Some(&tmp_ort),
            false,
        )
        .expect("Failed to load CPU mmap .ort session");
        assert!(tmp_ort.is_file(), "expected .opt2.ort cache to be created");
        assert_eq!(mmap_detector.provider_name, "CPU");
        let (mmap_dets, mmap_ms) = mmap_detector.detect(&ide_img, &opts).unwrap();
        println!("CPU mmap .ort sample_ai_ide.png: {mmap_ms:.2} ms -> {mmap_dets:?}");
        assert_eq!(mmap_dets.len(), cpu_dets.len());
        for (a, b) in mmap_dets.iter().zip(cpu_dets.iter()) {
            assert_eq!(a.category, b.category);
            assert!((a.confidence - b.confidence).abs() <= 0.01);
            assert!(box_iou(a.bbox, b.bbox) >= 0.98);
        }
        drop(mmap_detector);
        let _ = std::fs::remove_file(&tmp_ort);
    }

    #[test]
    fn test_int8_models_ort_mmap_parity() {
        let root = upstream_repo_root();
        let samples_dir = root.join("web").join("samples");
        if !samples_dir.is_dir() {
            return;
        }
        let ide_img = image::open(samples_dir.join("sample_ai_ide.png")).unwrap().to_rgb8();
        let tabs_img = image::open(samples_dir.join("sample_chrome_tabs.png")).unwrap().to_rgb8();
        let opts = DetectOptions::default();

        for filename in ["ui_privacy_v6_n_int8.onnx", "ui_privacy_v6_s_int8.onnx"] {
            let model_path = root.join("models").join(filename);
            if !model_path.is_file() {
                continue;
            }
            let tmp_ort = std::env::temp_dir().join(format!(
                "ui_privacy_test_{}_{}.opt2.ort",
                filename.trim_end_matches(".onnx"),
                std::process::id()
            ));
            let _ = std::fs::remove_file(&tmp_ort);
            let mut det = UIPrivacyDetector::load_with_ort_cache(&model_path, Some(&tmp_ort), false)
                .expect("Failed to load INT8 .ort mmap session");
            assert!(tmp_ort.is_file());
            assert_eq!(det.provider_name, "CPU");

            let (ide_dets, ide_ms) = det.detect(&ide_img, &opts).unwrap();
            let (tabs_dets, tabs_ms) = det.detect(&tabs_img, &opts).unwrap();
            println!("{filename} mmap: ide={ide_ms:.1}ms ({} dets) tabs={tabs_ms:.1}ms ({} dets)", ide_dets.len(), tabs_dets.len());
            assert_eq!(ide_dets.len(), 2);
            assert_eq!(tabs_dets.len(), 1);
            assert_eq!(tabs_dets[0].category, "browser_tabs");

            drop(det);
            let _ = std::fs::remove_file(&tmp_ort);
        }
    }
}
