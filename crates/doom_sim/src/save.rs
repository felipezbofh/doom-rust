//! Versioned save/load support for `DoomSim` (`DOOMRS_SAVE` v1).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::world::SimSavePayload;

pub const SAVE_MAGIC: &str = "DOOMRS_SAVE";
pub const SAVE_VERSION: u32 = 1;

#[derive(Error, Debug)]
pub enum SaveError {
    #[error("Serialization failed: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid save file header (expected '{SAVE_MAGIC}')")]
    BadMagic,
    #[error("Incompatible save version {found} (engine expects {SAVE_VERSION})")]
    VersionMismatch { found: u32 },
    #[error("Save is for map '{found}' which does not match loaded map '{expected}'")]
    MapMismatch { expected: String, found: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveEnvelope {
    pub magic: String,
    pub version: u32,
    pub map_name: String,
    pub state_hash: u64,
    pub payload: SimSavePayload,
}

impl SaveEnvelope {
    pub fn to_json(&self) -> Result<String, SaveError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(json: &str) -> Result<Self, SaveError> {
        let env: Self = serde_json::from_str(json)?;
        if env.magic != SAVE_MAGIC {
            return Err(SaveError::BadMagic);
        }
        if env.version != SAVE_VERSION {
            return Err(SaveError::VersionMismatch { found: env.version });
        }
        Ok(env)
    }
}
