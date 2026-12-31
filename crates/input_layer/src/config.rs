//! Persistent TOML configuration (`~/.config/doom-rs/config.toml` or platform equivalent).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameConfig {
    pub renderer_mode: String,   // "mode-a" | "mode-b"
    pub filter_mode: String,     // "nearest" | "bilinear" | "crt"
    pub internal_res: String,    // "320x200" | "640x400"
    pub fov_deg: f32,
    pub vsync: bool,
    pub sfx_volume: f32,
    pub music_volume: f32,
    pub muted: bool,
    pub head_bob: bool,
    pub screen_shake: f32,
    pub flash_intensity: f32,
    pub subtitles: bool,
    pub always_run: bool,
    pub freelook: bool,
    pub invert_y: bool,
    pub mouse_sensitivity: f32,
    pub left_deadzone: f32,
    pub right_deadzone: f32,
    pub look_sensitivity: f32,
    pub look_curve: f32,
    pub trigger_threshold: f32,
    pub rumble_enabled: bool,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            renderer_mode: "mode-b".into(),
            filter_mode: "crt".into(),
            internal_res: "640x400".into(),
            fov_deg: 72.0,
            vsync: true,
            sfx_volume: 0.8,
            music_volume: 0.38,
            muted: false,
            head_bob: true,
            screen_shake: 1.0,
            flash_intensity: 1.0,
            subtitles: false,
            always_run: true,
            freelook: false,
            invert_y: false,
            mouse_sensitivity: 1.0,
            left_deadzone: 0.16,
            right_deadzone: 0.14,
            look_sensitivity: 1.0,
            look_curve: 1.65,
            trigger_threshold: 0.28,
            rumble_enabled: true,
        }
    }
}

impl GameConfig {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("doom-rs")
            .join("config.toml")
    }

    pub fn load_or_default() -> Self {
        let path = Self::config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(cfg) = toml::from_str::<Self>(&text) {
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}
