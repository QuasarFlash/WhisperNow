use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const CONFIG_FILE_NAME: &str = "floating_pill.json";

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PillSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl PillSize {
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "small" | "sm" | "s" => Some(Self::Small),
            "medium" | "md" | "m" => Some(Self::Medium),
            "large" | "lg" | "l" => Some(Self::Large),
            _ => None,
        }
    }

    /// Logical `(width, height)` for the pill chrome (plus small outer shadow padding).
    #[must_use]
    pub const fn logical_size(self) -> (f64, f64) {
        match self {
            Self::Small => (164.0, 48.0),
            Self::Medium => (240.0, 58.0),
            Self::Large => (320.0, 72.0),
        }
    }

    /// Logical `(width, height)` when the inline size/options popover menu is open.
    #[must_use]
    pub const fn menu_logical_size(self) -> (f64, f64) {
        let (w, h) = self.logical_size();
        let min_w = if w < 236.0 { 236.0 } else { w };
        (min_w, h + 196.0)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PillConfig {
    pub visible: bool,
    pub size: PillSize,
    pub position: Option<(i32, i32)>,
    pub click_to_toggle: bool,
    pub show_when_idle: bool,
}

impl Default for PillConfig {
    fn default() -> Self {
        Self {
            visible: true,
            size: PillSize::Medium,
            position: None,
            click_to_toggle: true,
            show_when_idle: true,
        }
    }
}

/// Dependency-injected persistence port for floating pill preferences.
/// Stored in its own file so upstream `settings.json` stays 100% untouched.
pub trait PillConfigStore: Send + Sync {
    fn load(&self) -> PillConfig;
    fn save(&self, config: &PillConfig) -> io::Result<()>;
}

pub struct FilePillConfigStore {
    path: PathBuf,
}

impl FilePillConfigStore {
    #[must_use]
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(CONFIG_FILE_NAME),
        }
    }
}

impl PillConfigStore for FilePillConfigStore {
    fn load(&self) -> PillConfig {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return PillConfig::default();
        };
        serde_json::from_str::<PillConfig>(raw.trim_start_matches('\u{feff}')).unwrap_or_default()
    }

    fn save(&self, config: &PillConfig) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(config)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &self.path)
    }
}
