use crate::models::{ActiveOverride, WorkspaceState};
use std::path::Path;

pub fn load_workspace_state(path: &Path) -> WorkspaceState {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return WorkspaceState::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_workspace_state(path: &Path, ws: &WorkspaceState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(ws)
        .map_err(|e| format!("Failed to serialize workspace state: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to save workspace state: {e}"))
}

pub fn load_active_overrides(path: &Path) -> Vec<ActiveOverride> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_active_overrides(path: &Path, overrides: &[ActiveOverride]) {
    if overrides.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(overrides) {
        let _ = std::fs::write(path, json);
    }
}

pub fn clear_active_overrides(path: &Path) {
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_workspace_state_json() {
        let ws = WorkspaceState {
            hub_x: Some(1200),
            hub_y: Some(40),
        };
        let serialized = serde_json::to_string(&ws).expect("serialize");
        let parsed: WorkspaceState = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.hub_x, Some(1200));
        assert_eq!(parsed.hub_y, Some(40));
    }

    #[test]
    fn ignores_legacy_extra_fields_when_loading_workspace_state() {
        let legacy = r#"{"hubX":10,"hubY":20,"tabIcons":[{"tab":"shots"}],"windowRules":{}}"#;
        let parsed: WorkspaceState = serde_json::from_str(legacy).expect("deserialize legacy");
        assert_eq!(parsed.hub_x, Some(10));
        assert_eq!(parsed.hub_y, Some(20));
    }

    #[test]
    fn round_trips_active_override_journal() {
        let ov = vec![ActiveOverride {
            hwnd: 123456,
            pid: 9876,
            topmost: true,
            hidden: false,
            opacity: 200,
            click_through: true,
        }];
        let json = serde_json::to_string(&ov).expect("serialize");
        let back: Vec<ActiveOverride> = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, ov);
    }
}
