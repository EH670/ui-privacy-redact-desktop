use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::config::app_data_dir;
use crate::i18n::{fmt_downloading, fmt_verifying_sha};
use crate::detector::PrivacyClassMeta;

const EMBEDDED_MANIFEST_JSON: &str = include_str!("../models-manifest.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelManifest {
    pub upstream_repo: String,
    pub release_tag: String,
    pub default_model: String,
    pub classes: Vec<PrivacyClassMeta>,
    pub models: Vec<ModelEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    pub filename: String,
    pub backbone: String,
    pub imgsz: u32,
    pub size_bytes: u64,
    pub sha256: String,
    pub url: String,
    pub recommended: bool,
    pub notes: String,
}

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub model_id: String,
    pub filename: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: String,
}

pub fn load_manifest() -> Result<ModelManifest> {
    serde_json::from_str(EMBEDDED_MANIFEST_JSON)
        .context("Failed to parse embedded models-manifest.json")
}

pub fn models_cache_dir() -> PathBuf {
    app_data_dir().join("models")
}

pub fn cached_model_path(entry: &ModelEntry) -> PathBuf {
    models_cache_dir().join(&entry.filename)
}

pub fn cached_ort_mmap_path(onnx_path: &Path) -> PathBuf {
    let stem = onnx_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model");
    onnx_path.with_file_name(format!("{stem}.opt2.ort"))
}

pub fn compute_file_sha256(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let mut reader = BufReader::with_capacity(64 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_model_file(path: &Path, expected_sha256: &str) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    let actual = compute_file_sha256(path)?;
    Ok(actual.eq_ignore_ascii_case(expected_sha256.trim()))
}

/// Optional helper: locate sibling upstream dev repo model (`../ui-privacy-redact/models/<filename>`).
pub fn find_local_dev_model(filename: &str) -> Option<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd.clone());
        if let Some(p) = cwd.parent() {
            roots.push(p.to_path_buf());
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                roots.push(dir.to_path_buf());
                cur = dir.parent();
            } else {
                break;
            }
        }
    }

    for r in roots {
        let cand = r.join("ui-privacy-redact").join("models").join(filename);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub async fn download_and_verify_model<F>(entry: &ModelEntry, mut on_progress: F) -> Result<PathBuf>
where
    F: FnMut(DownloadProgress) + Send,
{
    let dir = models_cache_dir();
    fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create model cache dir {}", dir.display()))?;
    let dst = cached_model_path(entry);

    if dst.is_file() && verify_model_file(&dst, &entry.sha256).unwrap_or(false) {
        return Ok(dst);
    }

    // If sibling dev model already exists locally and passes SHA-256, copy it cleanly to cache
    if let Some(src) = find_local_dev_model(&entry.filename) {
        if verify_model_file(&src, &entry.sha256).unwrap_or(false) {
            let tmp = dst.with_extension("onnx.part");
            fs::copy(&src, &tmp)?;
            if dst.exists() {
                let _ = fs::remove_file(&dst);
            }
            fs::rename(&tmp, &dst)?;
            return Ok(dst);
        }
    }

    on_progress(DownloadProgress {
        model_id: entry.id.clone(),
        filename: entry.filename.clone(),
        downloaded_bytes: 0,
        total_bytes: entry.size_bytes,
        message: fmt_downloading(&entry.id, None),
    });

    let client = reqwest::Client::builder()
        .user_agent("ui-privacy-redact-desktop/0.1")
        .timeout(Duration::from_secs(300))
        .build()?;

    let resp = client
        .get(&entry.url)
        .send()
        .await
        .with_context(|| format!("HTTP request failed for {}", entry.url))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "Failed to download {}: HTTP {}",
            entry.filename,
            resp.status()
        ));
    }

    let total_bytes = resp.content_length().unwrap_or(entry.size_bytes);
    let tmp = dst.with_extension("onnx.part");
    let mut out = tokio::fs::File::create(&tmp).await?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emit = Instant::now();
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.context("Network stream interrupted while downloading model")?;
        out.write_all(&bytes).await?;
        hasher.update(&bytes);
        downloaded += bytes.len() as u64;

        if last_emit.elapsed() >= Duration::from_millis(250) || downloaded >= total_bytes {
            last_emit = Instant::now();
            let pct = if total_bytes > 0 {
                ((downloaded as f64 / total_bytes as f64) * 100.0).min(100.0) as u32
            } else {
                0
            };
            on_progress(DownloadProgress {
                model_id: entry.id.clone(),
                filename: entry.filename.clone(),
                downloaded_bytes: downloaded,
                total_bytes,
                message: fmt_downloading(&entry.id, Some(pct)),
            });
        }
    }

    out.flush().await?;
    drop(out);

    on_progress(DownloadProgress {
        model_id: entry.id.clone(),
        filename: entry.filename.clone(),
        downloaded_bytes: downloaded,
        total_bytes,
        message: fmt_verifying_sha(&entry.id),
    });

    let actual_hex = hex::encode(hasher.finalize());
    if !actual_hex.eq_ignore_ascii_case(entry.sha256.trim()) {
        let _ = fs::remove_file(&tmp);
        return Err(anyhow!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            entry.filename,
            entry.sha256,
            actual_hex
        ));
    }

    if dst.exists() {
        let _ = fs::remove_file(&dst);
    }
    fs::rename(&tmp, &dst)?;

    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_manifest_parses_and_verifies_upstream_models() {
        let manifest = load_manifest().expect("embedded manifest must parse");
        assert_eq!(manifest.default_model, "v6_s_int8");
        assert_eq!(manifest.models.len(), 1);
        assert_eq!(manifest.classes.len(), 4);

        for model in &manifest.models {
            let sibling = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("ui-privacy-redact")
                .join("models")
                .join(&model.filename);
            if sibling.is_file() {
                assert!(
                    verify_model_file(&sibling, &model.sha256).unwrap(),
                    "Upstream {} SHA-256 must match models-manifest.json",
                    model.filename
                );
            }
        }
    }
}
