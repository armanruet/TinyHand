use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const HF_BASE_URL: &str =
    "https://huggingface.co/TelegramMessenger/TinyASR/resolve/main/models";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    English,
    Bengali,
    SileroVad,
    TinyLid,
    TinyPar,
}

#[derive(Clone, Copy, Debug)]
pub struct ModelAsset {
    pub id: ModelId,
    pub label: &'static str,
    pub description: &'static str,
    /// Uncompressed filename stored in `<models_dir>/`
    pub filename: &'static str,
    /// Gzipped filename on HuggingFace
    pub remote_gz: &'static str,
    pub download_mb: f32,
    pub disk_mb: f32,
    /// Expected SHA-256 hex digest of the decompressed model file.
    pub sha256: &'static str,
    pub required: bool,
}

pub const MODEL_ASSETS: &[ModelAsset] = &[
    ModelAsset {
        id: ModelId::SileroVad,
        label: "Silero VAD",
        description: "Voice activity detection (required for all dictation)",
        filename: "silero_vad.onnx",
        remote_gz: "silero_vad.onnx.gz",
        download_mb: 1.9,
        disk_mb: 2.1,
        sha256: "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31",
        required: true,
    },
    ModelAsset {
        id: ModelId::English,
        label: "English Pack (en-es-it-pt)",
        description: "INT4 Zipformer model covering English (~59 MiB loaded)",
        filename: "en-es-it-pt.tzf",
        remote_gz: "en-es-it-pt.tzf.gz",
        download_mb: 32.2,
        disk_mb: 35.0,
        sha256: "93d31b5893148bc52012611ad0075fd84d1b51eee5b32bac8fca39fa1c8afdf3",
        required: false,
    },
    ModelAsset {
        id: ModelId::Bengali,
        label: "Bengali Pack (bn)",
        description: "INT4 Zipformer model covering Bengali (~55 MiB loaded)",
        filename: "bn.tzf",
        remote_gz: "bn.tzf.gz",
        download_mb: 35.8,
        disk_mb: 38.0,
        sha256: "4ffebaba81f6b29ea4a17e36c7027469b582ef53bd813c640176db3418bb8d04",
        required: false,
    },
    ModelAsset {
        id: ModelId::TinyLid,
        label: "TinyLID (Auto Language ID)",
        description: "Automatic English vs Bengali detection (loaded lazily & dropped after detect)",
        filename: "tinylid.bin",
        remote_gz: "tinylid.bin.gz",
        download_mb: 3.9,
        disk_mb: 4.2,
        sha256: "fd4535843d26625a3267b5ca269e145007c62188da718672930bb409653e64bc",
        required: false,
    },
    ModelAsset {
        id: ModelId::TinyPar,
        label: "TinyPar (Paragraph Splitter)",
        description: "Automatic paragraph breaks on long dictations (>300 chars)",
        filename: "tinypar.tpar",
        remote_gz: "tinypar.tpar.gz",
        download_mb: 0.7,
        disk_mb: 0.8,
        sha256: "0a1d94dd4580a67ba3a38946ff66681e2640bf02e411604410a12b6103896ac9",
        required: false,
    },
];

impl ModelAsset {
    pub fn by_id(id: ModelId) -> &'static ModelAsset {
        MODEL_ASSETS
            .iter()
            .find(|a| a.id == id)
            .expect("all ModelId variants exist in MODEL_ASSETS")
    }

    pub fn local_path(&self, models_dir: &Path) -> PathBuf {
        models_dir.join(self.filename)
    }

    pub fn is_installed(&self, models_dir: &Path) -> bool {
        let p = self.local_path(models_dir);
        p.metadata().map(|m| m.len() > 1024).unwrap_or(false)
    }

    pub fn download_url(&self) -> String {
        format!("{HF_BASE_URL}/{}", self.remote_gz)
    }
}

pub fn pack_for_lang(lang: &str) -> Option<&'static ModelAsset> {
    match lang {
        "en" => Some(ModelAsset::by_id(ModelId::English)),
        "bn" => Some(ModelAsset::by_id(ModelId::Bengali)),
        _ => None,
    }
}
