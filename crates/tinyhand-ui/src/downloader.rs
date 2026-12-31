use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tinyhand_core::{ModelAsset, ModelId, Sha256};

#[derive(Clone, Debug)]
pub enum DownloadState {
    Downloading { bytes_written: u64, expected_mb: f32 },
    Done,
    Error(String),
}

pub type DownloadMap = Arc<Mutex<HashMap<ModelId, DownloadState>>>;

/// Downloads a `.gz` model asset over HTTPS with explicit timeouts, caps decompressed
/// size to block gzip bombs, writes to an exclusive unique `.tmp` file (cleaned up on error),
/// and atomically renames it into place.
pub fn start_download(asset: &'static ModelAsset, models_dir: PathBuf, map: DownloadMap) {
    {
        let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(g.get(&asset.id), Some(DownloadState::Downloading { .. })) {
            return;
        }
        g.insert(
            asset.id,
            DownloadState::Downloading {
                bytes_written: 0,
                expected_mb: asset.disk_mb,
            },
        );
    }

    std::thread::spawn(move || {
        let res = download_streaming(asset, &models_dir, &map);
        let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
        match res {
            Ok(()) => {
                g.insert(asset.id, DownloadState::Done);
            }
            Err(e) => {
                g.insert(asset.id, DownloadState::Error(e));
            }
        }
    });
}

fn download_streaming(
    asset: &'static ModelAsset,
    models_dir: &std::path::Path,
    map: &DownloadMap,
) -> Result<(), String> {
    std::fs::create_dir_all(models_dir).map_err(|e| e.to_string())?;
    let url = asset.download_url();
    if !url.starts_with("https://") {
        return Err("refusing non-HTTPS model URL".into());
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .redirects(5)
        .build();

    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("HTTP download failed: {e}"))?;

    if !resp.get_url().starts_with("https://") {
        return Err("redirected to non-HTTPS URL".into());
    }

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = models_dir.join(format!(
        "{}.{}.{}.tmp",
        asset.filename,
        std::process::id(),
        nonce
    ));
    let final_path = asset.local_path(models_dir);

    let max_bytes: u64 = ((asset.disk_mb as u64).max(1) * 2 + 16) * 1024 * 1024;

    let write_res = (|| -> Result<(), String> {
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("failed to create temp file: {e}"))?;

        let mut decoder = GzDecoder::new(resp.into_reader());
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut total: u64 = 0;
        let mut since_update: u64 = 0;

        loop {
            let n = decoder
                .read(&mut buf)
                .map_err(|e| format!("gzip decode failed: {e}"))?;
            if n == 0 {
                break;
            }
            total = total.saturating_add(n as u64);
            if total > max_bytes {
                return Err("download exceeded maximum expected size (aborted)".into());
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            since_update += n as u64;
            if since_update >= 256 * 1024 {
                since_update = 0;
                if let Ok(mut g) = map.lock() {
                    g.insert(
                        asset.id,
                        DownloadState::Downloading {
                            bytes_written: total,
                            expected_mb: asset.disk_mb,
                        },
                    );
                }
            }
        }
        out.flush().map_err(|e| e.to_string())?;
        let actual_sha = hasher.finalize_hex();
        if !asset.sha256.is_empty() && actual_sha != asset.sha256 {
            return Err(format!(
                "SHA-256 verification failed (expected {}..., got {}...)",
                &asset.sha256[..12],
                &actual_sha[..12]
            ));
        }
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e);
    }

    if let Err(e) = std::fs::rename(&tmp_path, &final_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(e.to_string());
    }
    Ok(())
}
