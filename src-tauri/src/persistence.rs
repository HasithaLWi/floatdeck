use crate::models::{PriorityTier, WindowRule, WorkspaceState};
use std::path::Path;

pub fn normalize_rule_key(process_name: &str, url: Option<&str>) -> String {
    if let Some(u) = url {
        let trimmed = u.trim();
        if !trimmed.is_empty() {
            return format!("web:{}", trimmed.to_lowercase());
        }
    }
    format!("native:{}", process_name.trim().to_lowercase())
}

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

pub fn update_window_rule(ws: &mut WorkspaceState, key: String, priority: PriorityTier, opacity: u8) {
    ws.window_rules.insert(key, WindowRule { priority, opacity });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{HubTab, SavedTabIcon};

    #[test]
    fn normalizes_web_and_native_rule_keys() {
        assert_eq!(
            normalize_rule_key("FloatDeck WebView", Some("HTTPS://DevDocs.io")),
            "web:https://devdocs.io"
        );
        assert_eq!(
            normalize_rule_key("Notepad.EXE", None),
            "native:notepad.exe"
        );
    }

    #[test]
    fn round_trips_workspace_state_json() {
        let mut ws = WorkspaceState {
            hub_x: Some(1200),
            hub_y: Some(40),
            tab_icons: vec![SavedTabIcon {
                tab: HubTab::Shots,
                x: Some(900),
                y: Some(120),
            }],
            window_rules: Default::default(),
        };
        update_window_rule(&mut ws, "native:calc.exe".into(), PriorityTier::High, 210);

        let serialized = serde_json::to_string(&ws).expect("serialize");
        let parsed: WorkspaceState = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.hub_x, Some(1200));
        assert_eq!(parsed.tab_icons.len(), 1);
        assert_eq!(parsed.tab_icons[0].tab, HubTab::Shots);
        assert_eq!(
            parsed.window_rules.get("native:calc.exe").map(|r| (r.priority, r.opacity)),
            Some((PriorityTier::High, 210))
        );
    }
}
