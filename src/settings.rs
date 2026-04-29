use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub autostart_with_windows: bool,
    #[serde(default)]
    pub auto_block_with_vrchat: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            autostart_with_windows: false,
            auto_block_with_vrchat: false,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        std::fs::read_to_string("settings.json")
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(data) = serde_json::to_string_pretty(self) {
            std::fs::write("settings.json", data).ok();
        }
    }
}
