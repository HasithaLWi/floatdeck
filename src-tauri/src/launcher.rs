use crate::models::{LaunchTargetKind, LauncherItem, PriorityTier};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub fn builtin_launcher_items() -> Vec<LauncherItem> {
    vec![
        LauncherItem {
            id: "builtin-scratchpad".into(),
            name: "Quick Scratchpad".into(),
            subtitle: "Floating local notes pad (offline)".into(),
            kind: LaunchTargetKind::BuiltInTool,
            target: "scratchpad.html".into(),
            args: vec![],
            category: "Mini-Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "builtin-timer".into(),
            name: "Focus Timer".into(),
            subtitle: "Floating Pomodoro & stopwatch".into(),
            kind: LaunchTargetKind::BuiltInTool,
            target: "timer.html".into(),
            args: vec![],
            category: "Mini-Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "web-devdocs".into(),
            name: "DevDocs".into(),
            subtitle: "Fast developer API reference".into(),
            kind: LaunchTargetKind::WebView,
            target: "https://devdocs.io".into(),
            args: vec![],
            category: "Web Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "web-excalidraw".into(),
            name: "Excalidraw".into(),
            subtitle: "Floating diagram & sketch board".into(),
            kind: LaunchTargetKind::WebView,
            target: "https://excalidraw.com".into(),
            args: vec![],
            category: "Web Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "web-chatgpt".into(),
            name: "ChatGPT".into(),
            subtitle: "Floating AI assistant window".into(),
            kind: LaunchTargetKind::WebView,
            target: "https://chatgpt.com".into(),
            args: vec![],
            category: "Web Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "web-ytmusic".into(),
            name: "YouTube Music".into(),
            subtitle: "Floating mini media player".into(),
            kind: LaunchTargetKind::WebView,
            target: "https://music.youtube.com".into(),
            args: vec![],
            category: "Web Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "native-terminal".into(),
            name: "Windows Terminal".into(),
            subtitle: "wt.exe • Native CLI shell".into(),
            kind: LaunchTargetKind::NativeApp,
            target: "wt.exe".into(),
            args: vec![],
            category: "Native Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "native-notepad".into(),
            name: "Notepad".into(),
            subtitle: "notepad.exe • Fast text editor".into(),
            kind: LaunchTargetKind::NativeApp,
            target: "notepad.exe".into(),
            args: vec![],
            category: "Native Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "native-calc".into(),
            name: "Calculator".into(),
            subtitle: "calc.exe • Quick math helper".into(),
            kind: LaunchTargetKind::NativeApp,
            target: "calc.exe".into(),
            args: vec![],
            category: "Native Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "native-explorer".into(),
            name: "File Explorer".into(),
            subtitle: "explorer.exe • File browser".into(),
            kind: LaunchTargetKind::NativeApp,
            target: "explorer.exe".into(),
            args: vec![],
            category: "Native Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
        LauncherItem {
            id: "native-paint".into(),
            name: "Paint".into(),
            subtitle: "mspaint.exe • Quick markup".into(),
            kind: LaunchTargetKind::NativeApp,
            target: "mspaint.exe".into(),
            args: vec![],
            category: "Native Apps".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        },
    ]
}

fn scan_lnk_dir(dir: &Path, depth: usize, seen: &mut HashSet<String>, out: &mut Vec<LauncherItem>) {
    if depth > 2 || out.len() >= 60 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= 60 {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            scan_lnk_dir(&path, depth + 1, seen, out);
            continue;
        }
        let is_lnk = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false);
        if !is_lnk {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_lowercase();
        if lower.contains("uninstall") || lower.contains("readme") || lower.contains("help") {
            continue;
        }
        if !seen.insert(lower.clone()) {
            continue;
        }
        let full_path = path.to_string_lossy().to_string();
        out.push(LauncherItem {
            id: format!("start-{}", lower.replace(' ', "-")),
            name: stem.to_string(),
            subtitle: "Start Menu app".into(),
            kind: LaunchTargetKind::NativeApp,
            target: full_path,
            args: vec![],
            category: "Installed".into(),
            custom: false,
            default_priority: PriorityTier::Normal,
        });
    }
}

pub fn discover_start_menu_apps() -> Vec<LauncherItem> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(program_data) = std::env::var("ProgramData") {
        let dir = PathBuf::from(program_data).join("Microsoft/Windows/Start Menu/Programs");
        scan_lnk_dir(&dir, 0, &mut seen, &mut results);
    }
    if let Ok(app_data) = std::env::var("APPDATA") {
        let dir = PathBuf::from(app_data).join("Microsoft/Windows/Start Menu/Programs");
        scan_lnk_dir(&dir, 0, &mut seen, &mut results);
    }
    results.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    results
}

pub fn load_custom_items(path: &Path) -> Vec<LauncherItem> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_custom_items(path: &Path, items: &[LauncherItem]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(items)
        .map_err(|e| format!("Failed to serialize custom items: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to save custom items: {e}"))
}

/// Checks whether a newly opened native window belongs to the launched executable target,
/// preventing accidental attachment of unrelated popup windows.
pub fn native_process_matches(target: &str, process_name: &str) -> bool {
    let target_stem = Path::new(target.trim())
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let proc_stem = Path::new(process_name.trim())
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if target_stem.is_empty() || proc_stem.is_empty() {
        return false;
    }
    if target_stem == proc_stem || proc_stem.contains(&target_stem) {
        return true;
    }
    matches!(
        (target_stem.as_str(), proc_stem.as_str()),
        ("wt", "windowsterminal") | ("calc", "calculatorapp") | ("calc", "applicationframehost")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_expected_native_process_names_only() {
        assert!(native_process_matches("notepad.exe", "Notepad.exe"));
        assert!(native_process_matches("wt.exe", "WindowsTerminal.exe"));
        assert!(native_process_matches("calc.exe", "CalculatorApp.exe"));
        assert!(!native_process_matches("notepad.exe", "chrome.exe"));
    }
}
