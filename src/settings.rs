use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub autostart_with_windows: bool,
    #[serde(default)]
    pub auto_block_with_vrchat: bool,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 公開済みの版が保存した設定を、新しい版でも読めることを保証する。
    #[test]
    fn reads_settings_from_released_versions() {
        let v2_0 = r#"{"autostart_with_windows": true, "auto_block_with_vrchat": true}"#;
        let settings: Settings = serde_json::from_str(v2_0).unwrap();
        assert!(settings.autostart_with_windows);
        assert!(settings.auto_block_with_vrchat);
    }

    #[test]
    fn fills_missing_fields_with_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.autostart_with_windows);
        assert!(!settings.auto_block_with_vrchat);
    }
}
