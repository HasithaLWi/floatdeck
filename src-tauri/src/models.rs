use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HubTab {
    Active,
    Launch,
    Shots,
}

impl HubTab {
    pub fn as_str(self) -> &'static str {
        match self {
            HubTab::Active => "active",
            HubTab::Launch => "launch",
            HubTab::Shots => "shots",
        }
    }

    pub fn window_label(self) -> String {
        format!("float-icon-tab-{}", self.as_str())
    }

    pub fn title(self) -> &'static str {
        match self {
            HubTab::Active => "Active Windows",
            HubTab::Launch => "App Launcher",
            HubTab::Shots => "Screenshots",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            HubTab::Active => "Active",
            HubTab::Launch => "Launch",
            HubTab::Shots => "Shots",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabFloatIconPayload {
    pub tab: HubTab,
    pub label: String,
    pub title: String,
    pub short_label: String,
    pub badge_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTabIcon {
    pub tab: HubTab,
    pub x: Option<i32>,
    pub y: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowRule {
    pub priority: PriorityTier,
    pub opacity: u8,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    pub hub_x: Option<i32>,
    pub hub_y: Option<i32>,
    pub tab_icons: Vec<SavedTabIcon>,
    pub window_rules: HashMap<String, WindowRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub combo: String,
    pub action: String,
    pub registered: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub author: String,
    pub team: String,
    pub github_url: String,
    pub shortcuts: Vec<ShortcutStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuitImpact {
    pub hidden_count: usize,
    pub ghost_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorityTier {
    Normal = 0,
    Pinned = 1,
    High = 2,
}

impl PriorityTier {
    pub fn is_topmost(self) -> bool {
        !matches!(self, PriorityTier::Normal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Native,
    Web,
    StickyShot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapPreset {
    MiniTopRight,
    MiniBottomRight,
    FloatingCard,
    SideStripLeft,
    SideStripRight,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWindow {
    pub id: String,
    pub label: Option<String>,
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub process_name: String,
    pub kind: WindowKind,
    pub priority: PriorityTier,
    pub hidden_to_bubble: bool,
    pub opacity: u8,
    pub click_through: bool,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenDesktopWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    pub process_name: String,
    pub already_managed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchTargetKind {
    NativeApp,
    WebView,
    BuiltInTool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LauncherItem {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub kind: LaunchTargetKind,
    pub target: String,
    pub args: Vec<String>,
    pub category: String,
    pub custom: bool,
    pub default_priority: PriorityTier,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCustomItemRequest {
    pub name: String,
    pub kind: LaunchTargetKind,
    pub target: String,
    pub category: Option<String>,
    pub default_priority: Option<PriorityTier>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotRecord {
    pub id: String,
    pub window_id: String,
    pub window_title: String,
    pub file_path: String,
    pub file_name: String,
    pub width: u32,
    pub height: u32,
    pub created_at: String,
    pub preview_data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotPinRequest {
    pub file_path: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_ordering_ranks_high_above_pinned_above_normal() {
        assert!(PriorityTier::High > PriorityTier::Pinned);
        assert!(PriorityTier::Pinned > PriorityTier::Normal);
        assert!(!PriorityTier::Normal.is_topmost());
        assert!(PriorityTier::Pinned.is_topmost());
        assert!(PriorityTier::High.is_topmost());
    }
}
