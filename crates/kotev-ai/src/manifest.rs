//! The models KotevIQ ships, each pinned by SHA-256 and size, and the check that runs before a
//! model file is used (threat: a tampered model file, "model supply chain").
//!
//! A model is loaded only through [`VerifiedModel`], and only [`verify_model`] makes one. An
//! entry whose hash is not pinned yet refuses to load: the check is never skipped.
//!
//! # Licences (checked 19 December 2026)
//!
//! - Qwen3 8B and Qwen3 14B, GGUF: Apache-2.0.
//! - Phi-4-mini: MIT. Microsoft publishes no official GGUF, so a community conversion has to be
//!   reviewed and pinned by its own hash.
//! - `BAAI/bge-m3` (`ggml-org/bge-m3-Q8_0-GGUF`, `bge-m3-q8_0.gguf`): MIT (ADR-0057). Native
//!   1,024-dimensional dense multilingual embeddings (8,192-token context, CLS pooling), replacing
//!   `EmbeddingGemma` 300M which was blocked on its non-permissive Gemma Terms of Use (ADR-0011,
//!   ADR-0019).
//! - The specification names "a 12–14B model such as Gemma 4 12B" for the 32 GB tier. Both
//!   Gemma 4 12B and Qwen3 14B are Apache-2.0 (checked on 2026-11-26). This manifest lists
//!   Qwen3 14B so every generation tier comes from one model family; the choice is open until
//!   the three-laptop benchmark (ADR-0022, decision 5).

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::AiError;

const GIB: u64 = 1024 * 1024 * 1024;

/// The RAM of the PC a generation model is sized for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Ram8Gb,
    Ram16Gb,
    /// 32 GB, or a GPU: the Authority's PC.
    Ram32Gb,
}

impl Tier {
    /// Maps physical RAM below 12 GiB to `Ram8Gb`, below 28 GiB to `Ram16Gb`, and above to `Ram32Gb`.
    pub const fn for_ram_bytes(ram_bytes: u64) -> Self {
        if ram_bytes < 12 * GIB {
            Self::Ram8Gb
        } else if ram_bytes < 28 * GIB {
            Self::Ram16Gb
        } else {
            Self::Ram32Gb
        }
    }

    /// Preferred model tiers to check in descending RAM order.
    pub const fn fallback_order(self) -> &'static [Self] {
        match self {
            Self::Ram8Gb => &[Self::Ram8Gb],
            Self::Ram16Gb => &[Self::Ram16Gb, Self::Ram8Gb],
            Self::Ram32Gb => &[Self::Ram32Gb, Self::Ram16Gb, Self::Ram8Gb],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    Generation(Tier),
    /// One embedding model serves every tier.
    Embedding,
}

/// What a model file must be. A model is used only once its hash is pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pin {
    /// Not pinned yet. Loading refuses, it does not skip the check.
    Unset,
    Sha256 {
        hex: &'static str,
        size_bytes: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelEntry {
    pub file_name: &'static str,
    pub role: ModelRole,
    /// SPDX identifier, or a `LicenseRef-` for a licence SPDX does not list.
    pub licence: &'static str,
    pub pin: Pin,
}

/// Every model KotevIQ ships.
pub const MANIFEST: &[ModelEntry] = &[
    ModelEntry {
        file_name: "Phi-4-mini-instruct-Q4_K_M.gguf",
        role: ModelRole::Generation(Tier::Ram8Gb),
        licence: "MIT",
        pin: Pin::Unset,
    },
    ModelEntry {
        file_name: "Qwen3-8B-Q4_K_M.gguf",
        role: ModelRole::Generation(Tier::Ram16Gb),
        licence: "Apache-2.0",
        // Official Qwen/Qwen3-8B-GGUF rev 7c41481f57cb95916b40956ab2f0b139b296d974 (verified 2026-12-19).
        pin: Pin::Sha256 {
            hex: "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785",
            size_bytes: 5_027_783_488,
        },
    },
    ModelEntry {
        file_name: "Qwen3-14B-Q4_K_M.gguf",
        role: ModelRole::Generation(Tier::Ram32Gb),
        licence: "Apache-2.0",
        pin: Pin::Unset,
    },
    ModelEntry {
        file_name: "bge-m3-q8_0.gguf",
        role: ModelRole::Embedding,
        licence: "MIT",
        // Official ggml-org/bge-m3-Q8_0-GGUF rev 9eba04c5d75ba5a1595e45de734d36bef4e5cb98
        // converted from MIT-licensed BAAI/bge-m3 (verified 2026-12-19; ADR-0057).
        pin: Pin::Sha256 {
            hex: "aa473d51f451a22f0fcf39ba3330c14bed38a385712b1113440f69df4047a173",
            size_bytes: 634_553_760,
        },
    },
];

/// The manifest entry for a role, if one exists.
pub fn model_for(role: ModelRole) -> Option<&'static ModelEntry> {
    MANIFEST.iter().find(|entry| entry.role == role)
}

/// A model file whose size and SHA-256 matched its manifest entry when it was checked.
///
/// shortcut: the file is not locked between this check and llama-server opening it, so the model
/// folder must be writable only by the installer. Hand llama-server an open handle if that changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedModel {
    entry: ModelEntry,
    path: PathBuf,
}

impl VerifiedModel {
    pub fn entry(&self) -> &ModelEntry {
        &self.entry
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Checks a model file against its entry. Reads the whole file: a few seconds for a 5 GB model.
pub fn verify_model(entry: &ModelEntry, path: &Path) -> Result<VerifiedModel, AiError> {
    let Pin::Sha256 { hex: expected, size_bytes } = entry.pin else {
        return Err(AiError::ModelHashUnset);
    };
    let mut file = File::open(path).map_err(|_| AiError::ModelUnreadable)?;
    let size = file.metadata().map_err(|_| AiError::ModelUnreadable)?.len();
    if size != size_bytes {
        return Err(AiError::ModelSizeMismatch);
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        let read = file.read(&mut buffer).map_err(|_| AiError::ModelUnreadable)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    if hex::encode(hasher.finalize()) != expected {
        return Err(AiError::ModelHashMismatch);
    }
    Ok(VerifiedModel { entry: *entry, path: path.to_path_buf() })
}
