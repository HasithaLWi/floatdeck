use crate::launcher;
use crate::models;
use crate::persistence;
use crate::screenshot;
use crate::win32;

use models::{
    AppInfo, HubTab, LaunchTargetKind, LauncherItem, ManagedWindow, NewCustomItemRequest,
    OpenDesktopWindow, PriorityTier, QuitImpact, SavedTabIcon, ScreenshotRecord, ShortcutStatus,
    SnapPreset, SnapshotPinRequest, TabFloatIconPayload, WindowKind, WorkspaceState,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalPosition, RunEvent, State,
    WebviewUrl, WebviewWindowBuilder,
};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use win32::WinHookEvent;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_AUTHOR: &str = "HasithWLi";
const APP_TEAM: &str = "Team Zentynova";
const APP_GITHUB_URL: &str = "https://github.com/HasithaLWi/floatdeck";

struct AppState {
    managed: HashMap<String, ManagedWindow>,
    custom_items: Vec<LauncherItem>,
    start_menu_items: Vec<LauncherItem>,
    screenshots: Vec<ScreenshotRecord>,
    sticky_payloads: HashMap<String, SnapshotPinRequest>,
    tab_icon_hwnds: HashMap<HubTab, isize>,
    shortcuts: Vec<ShortcutStatus>,
    workspace: WorkspaceState,
    next_seq: u64,
    hub_expanded: bool,
    shutting_down: bool,
    screenshots_dir: PathBuf,
    custom_items_path: PathBuf,
    workspace_path: PathBuf,
}

type SharedState = Arc<Mutex<AppState>>;

fn get_window_hwnd(win: &tauri::WebviewWindow) -> Option<isize> {
    #[cfg(windows)]
    {
        win.hwnd().ok().map(|h| h.0 as isize)
    }
    #[cfg(not(windows))]
    {
        let _ = win;
        None
    }
}

fn get_overlay_hwnds(app: &AppHandle, state: &SharedState) -> Vec<isize> {
    let mut overlays = Vec::new();
    {
        let guard = state.lock().unwrap();
        for &hwnd in guard.tab_icon_hwnds.values() {
            if hwnd != 0 {
                overlays.push(hwnd);
            }
        }
    }
    if let Some(hub) = app.get_webview_window("main").and_then(|w| get_window_hwnd(&w)) {
        overlays.push(hub);
    }
    overlays
}

fn next_id(state: &mut AppState, prefix: &str) -> String {
    state.next_seq += 1;
    format!("{prefix}-{}", state.next_seq)
}

fn emit_state_changed(app: &AppHandle) {
    let _ = app.emit("floatdeck://state-updated", ());
}

fn emit_tab_icons_updated(app: &AppHandle) {
    let _ = app.emit("floatdeck://tab-icons-updated", ());
}

fn persist_workspace_locked(guard: &AppState) {
    let _ = persistence::save_workspace_state(&guard.workspace_path, &guard.workspace);
}

fn snapshot_overlay_positions_and_save(app: &AppHandle, state: &SharedState) {
    let hub_pos = app
        .get_webview_window("main")
        .and_then(|w| w.outer_position().ok());

    let tabs: Vec<HubTab> = {
        let guard = state.lock().unwrap();
        guard.tab_icon_hwnds.keys().copied().collect()
    };

    let mut tab_icons = Vec::new();
    for tab in tabs {
        let label = tab.window_label();
        let pos = app
            .get_webview_window(&label)
            .and_then(|w| w.outer_position().ok());
        tab_icons.push(SavedTabIcon {
            tab,
            x: pos.map(|p| p.x),
            y: pos.map(|p| p.y),
        });
    }

    let mut guard = state.lock().unwrap();
    if let Some(p) = hub_pos {
        guard.workspace.hub_x = Some(p.x);
        guard.workspace.hub_y = Some(p.y);
    }
    guard.workspace.tab_icons = tab_icons;
    persist_workspace_locked(&guard);
}

fn reconcile_and_sort_managed(app: &AppHandle, state: &SharedState) -> Vec<ManagedWindow> {
    let mut stack_pairs = Vec::new();
    let list: Vec<ManagedWindow> = {
        let mut guard = state.lock().unwrap();
        guard.managed.retain(|_, w| match w.kind {
            WindowKind::Native => win32::is_valid_window(w.hwnd),
            WindowKind::Web | WindowKind::StickyShot => {
                if let Some(label) = &w.label {
                    app.get_webview_window(label).is_some()
                } else {
                    false
                }
            }
        });

        for w in guard.managed.values_mut() {
            if matches!(w.kind, WindowKind::Native) {
                let live_title = win32::get_window_title_by_raw(w.hwnd);
                if !live_title.trim().is_empty() {
                    w.title = live_title;
                }
            }
            if !w.hidden_to_bubble {
                stack_pairs.push((w.hwnd, w.priority));
            }
        }

        let mut vals: Vec<ManagedWindow> = guard.managed.values().cloned().collect();
        vals.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| a.hidden_to_bubble.cmp(&b.hidden_to_bubble))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        });
        vals
    };

    let overlays = get_overlay_hwnds(app, state);
    win32::enforce_priority_stack(&overlays, &stack_pairs);
    list
}

fn restore_all_on_exit(state: &SharedState) {
    let guard = state.lock().unwrap();
    for w in guard.managed.values() {
        if matches!(w.kind, WindowKind::Native) && win32::is_valid_window(w.hwnd) {
            if w.click_through {
                let _ = win32::set_window_click_through(w.hwnd, false, 255);
            }
            if w.opacity < 255 {
                let _ = win32::set_window_opacity(w.hwnd, 255);
            }
            if w.hidden_to_bubble {
                let _ = win32::set_window_hidden(w.hwnd, false);
            }
        }
    }
}

fn panic_restore_all(app: &AppHandle, state: &SharedState) {
    let web_labels: Vec<(String, bool, bool)> = {
        let mut guard = state.lock().unwrap();
        let mut labels = Vec::new();
        for w in guard.managed.values_mut() {
            match w.kind {
                WindowKind::Native => {
                    if win32::is_valid_window(w.hwnd) {
                        if w.click_through {
                            let _ = win32::set_window_click_through(w.hwnd, false, 255);
                        }
                        if w.opacity < 255 {
                            let _ = win32::set_window_opacity(w.hwnd, 255);
                        }
                        if w.hidden_to_bubble {
                            let _ = win32::set_window_hidden(w.hwnd, false);
                        }
                    }
                }
                WindowKind::Web | WindowKind::StickyShot => {
                    if let Some(label) = &w.label {
                        labels.push((label.clone(), w.hidden_to_bubble, w.click_through));
                    }
                    if w.hwnd != 0 && w.opacity < 255 {
                        let _ = win32::set_window_opacity(w.hwnd, 255);
                    }
                }
            }
            w.hidden_to_bubble = false;
            w.click_through = false;
            w.opacity = 255;
        }
        labels
    };

    for (label, was_hidden, was_ghost) in web_labels {
        if let Some(win) = app.get_webview_window(&label) {
            if was_ghost {
                let _ = win.set_ignore_cursor_events(false);
            }
            if was_hidden {
                let _ = win.show();
                let _ = win.unminimize();
            }
        }
    }

    if let Some(hub) = app.get_webview_window("main") {
        let _ = hub.show();
        let _ = hub.unminimize();
        let _ = hub.set_focus();
    }
    emit_state_changed(app);
    let _ = app.emit(
        "floatdeck://toast",
        "Panic Restore: all hidden and ghost windows restored",
    );
}

fn perform_quit(app: &AppHandle, state: &SharedState) {
    {
        let mut guard = state.lock().unwrap();
        if guard.shutting_down {
            return;
        }
        guard.shutting_down = true;
    }
    // Snapshot bubble & detached tab positions BEFORE closing them.
    snapshot_overlay_positions_and_save(app, state);
    restore_all_on_exit(state);
    let _ = app.global_shortcut().unregister_all();

    let extra_labels: Vec<String> = {
        let guard = state.lock().unwrap();
        let mut labels: Vec<String> = guard
            .tab_icon_hwnds
            .keys()
            .map(|t| t.window_label())
            .collect();
        labels.extend(guard.sticky_payloads.keys().cloned());
        labels
    };
    for label in extra_labels {
        if let Some(win) = app.get_webview_window(&label) {
            let _ = win.close();
        }
    }

    app.exit(0);
}

fn apply_hub_size_and_clamp(app: &AppHandle, expanded: bool) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main hub window not found".to_string())?;

    let (target_w, target_h) = if expanded {
        (440.0_f64, 620.0_f64)
    } else {
        (64.0_f64, 64.0_f64)
    };

    let scale = win.scale_factor().unwrap_or(1.0);
    let current_pos = win
        .outer_position()
        .unwrap_or(PhysicalPosition::new(40, 40));

    win.set_size(LogicalSize::new(target_w, target_h))
        .map_err(|e| format!("Failed to resize hub: {e}"))?;

    #[cfg(windows)]
    if let Some(hub_hwnd) = get_window_hwnd(&win) {
        let work = win32::get_monitor_work_area(hub_hwnd);
        let phys_w = (target_w * scale).round() as i32;
        let phys_h = (target_h * scale).round() as i32;
        let margin = (12.0 * scale).round() as i32;

        let max_x = (work.right - phys_w - margin).max(work.left + margin);
        let max_y = (work.bottom - phys_h - margin).max(work.top + margin);
        let clamped_x = current_pos.x.clamp(work.left + margin, max_x);
        let clamped_y = current_pos.y.clamp(work.top + margin, max_y);

        if clamped_x != current_pos.x || clamped_y != current_pos.y {
            let _ = win.set_position(PhysicalPosition::new(clamped_x, clamped_y));
        }
    }

    let _ = win.set_always_on_top(true);
    Ok(())
}

fn spawn_tab_icon_internal(
    tab: HubTab,
    saved_x: Option<i32>,
    saved_y: Option<i32>,
    app: &AppHandle,
    state: &SharedState,
) -> Result<(), String> {
    let label = tab.window_label();
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let idx = match tab {
        HubTab::Active => 0.0,
        HubTab::Launch => 1.0,
        HubTab::Shots => 2.0,
    };

    let mut builder =
        WebviewWindowBuilder::new(app, &label, WebviewUrl::App("float-icon.html".into()))
            .title(format!("FloatDeck · {}", tab.short_label()))
            .inner_size(56.0, 56.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .shadow(false)
            .visible(true);

    let use_saved = match (saved_x, saved_y) {
        (Some(x), Some(y)) => win32::is_point_on_any_monitor(x, y),
        _ => false,
    };

    if !use_saved {
        let base_pos = app
            .get_webview_window("main")
            .and_then(|w| w.outer_position().ok())
            .map(|p| (p.x as f64, p.y as f64));
        if let Some((bx, by)) = base_pos {
            let scale = app
                .get_webview_window("main")
                .and_then(|w| w.scale_factor().ok())
                .unwrap_or(1.0);
            let lx = bx / scale;
            let ly = by / scale;
            builder = builder.position((lx - 66.0).max(16.0), ly + idx * 64.0);
        } else {
            builder = builder.position(60.0, 100.0 + idx * 64.0);
        }
    }

    let win = builder
        .build()
        .map_err(|e| format!("Failed to spawn floating tab icon: {e}"))?;

    if use_saved {
        if let (Some(x), Some(y)) = (saved_x, saved_y) {
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }

    let hwnd = get_window_hwnd(&win).unwrap_or(0);
    {
        let mut guard = state.lock().unwrap();
        guard.tab_icon_hwnds.insert(tab, hwnd);
    }

    let app_clone = app.clone();
    let state_clone = Arc::clone(state);
    win.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let mut guard = state_clone.lock().unwrap();
            guard.tab_icon_hwnds.remove(&tab);
            drop(guard);
            emit_tab_icons_updated(&app_clone);
        }
    });

    snapshot_overlay_positions_and_save(app, state);
    let overlays = get_overlay_hwnds(app, state);
    win32::enforce_priority_stack(&overlays, &[]);
    emit_tab_icons_updated(app);
    Ok(())
}

fn parse_tab_from_label(label: &str) -> Option<HubTab> {
    match label {
        "float-icon-tab-active" => Some(HubTab::Active),
        "float-icon-tab-launch" => Some(HubTab::Launch),
        "float-icon-tab-shots" => Some(HubTab::Shots),
        _ => None,
    }
}

#[tauri::command]
fn get_app_info(state: State<'_, SharedState>) -> AppInfo {
    let guard = state.lock().unwrap();
    AppInfo {
        version: APP_VERSION.into(),
        author: APP_AUTHOR.into(),
        team: APP_TEAM.into(),
        github_url: APP_GITHUB_URL.into(),
        shortcuts: guard.shortcuts.clone(),
    }
}

#[tauri::command]
fn get_quit_impact(state: State<'_, SharedState>) -> QuitImpact {
    let guard = state.lock().unwrap();
    let hidden_count = guard
        .managed
        .values()
        .filter(|w| matches!(w.kind, WindowKind::Native) && w.hidden_to_bubble)
        .count();
    let ghost_count = guard
        .managed
        .values()
        .filter(|w| matches!(w.kind, WindowKind::Native) && w.click_through)
        .count();
    QuitImpact {
        hidden_count,
        ghost_count,
    }
}

#[tauri::command]
fn quit_floatdeck(app: AppHandle, state: State<'_, SharedState>) {
    perform_quit(&app, state.inner());
}

#[tauri::command]
fn panic_restore_windows(app: AppHandle, state: State<'_, SharedState>) {
    panic_restore_all(&app, state.inner());
}

#[tauri::command]
fn list_tab_float_icons(state: State<'_, SharedState>) -> Vec<HubTab> {
    let guard = state.lock().unwrap();
    guard.tab_icon_hwnds.keys().copied().collect()
}

#[tauri::command]
fn spawn_tab_float_icon(
    tab: HubTab,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let saved = {
        let guard = state.lock().unwrap();
        guard
            .workspace
            .tab_icons
            .iter()
            .find(|i| i.tab == tab)
            .map(|i| (i.x, i.y))
            .unwrap_or((None, None))
    };
    spawn_tab_icon_internal(tab, saved.0, saved.1, &app, state.inner())
}

#[tauri::command]
fn remove_tab_float_icon(
    tab: HubTab,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let label = tab.window_label();
    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.close();
    }
    {
        let mut guard = state.lock().unwrap();
        guard.tab_icon_hwnds.remove(&tab);
        guard.workspace.tab_icons.retain(|i| i.tab != tab);
        persist_workspace_locked(&guard);
    }
    emit_tab_icons_updated(&app);
    Ok(())
}

#[tauri::command]
fn get_tab_float_icon_payload(
    label: String,
    state: State<'_, SharedState>,
) -> Result<TabFloatIconPayload, String> {
    let tab = parse_tab_from_label(&label)
        .ok_or_else(|| format!("Unknown floating tab icon label: {label}"))?;
    let guard = state.lock().unwrap();
    let badge_count = match tab {
        HubTab::Active => guard.managed.len(),
        HubTab::Launch => 0,
        HubTab::Shots => guard.screenshots.len(),
    };
    Ok(TabFloatIconPayload {
        tab,
        label,
        title: tab.title().into(),
        short_label: tab.short_label().into(),
        badge_count,
    })
}

#[tauri::command]
fn activate_tab_float_icon(
    tab: HubTab,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    apply_hub_size_and_clamp(&app, true)?;
    {
        let mut guard = state.lock().unwrap();
        guard.hub_expanded = true;
    }
    let _ = app.emit("floatdeck://hub-mode", true);
    let _ = app.emit("floatdeck://open-tab", tab.as_str());
    Ok(())
}

#[tauri::command]
fn list_managed_windows(app: AppHandle, state: State<'_, SharedState>) -> Vec<ManagedWindow> {
    reconcile_and_sort_managed(&app, state.inner())
}

#[tauri::command]
fn list_desktop_windows(state: State<'_, SharedState>) -> Vec<OpenDesktopWindow> {
    let managed_hwnds: Vec<isize> = {
        let guard = state.lock().unwrap();
        guard.managed.values().map(|w| w.hwnd).collect()
    };
    win32::enumerate_open_windows(std::process::id(), &managed_hwnds)
}

#[tauri::command]
fn get_launcher_items(state: State<'_, SharedState>) -> Vec<LauncherItem> {
    let guard = state.lock().unwrap();
    let mut items = launcher::builtin_launcher_items();
    items.extend(guard.custom_items.clone());
    items.extend(guard.start_menu_items.clone());
    items
}

#[tauri::command]
fn add_custom_launcher_item(
    req: NewCustomItemRequest,
    state: State<'_, SharedState>,
) -> Result<LauncherItem, String> {
    let name = req.name.trim().to_string();
    let target = req.target.trim().to_string();
    if name.is_empty() || target.is_empty() {
        return Err("Name and target cannot be empty".into());
    }
    if matches!(req.kind, LaunchTargetKind::WebView)
        && !target.starts_with("http://")
        && !target.starts_with("https://")
    {
        return Err("Web app URL must start with http:// or https://".into());
    }

    let mut guard = state.lock().unwrap();
    let id = next_id(&mut guard, "custom");
    let item = LauncherItem {
        id,
        name,
        subtitle: target.clone(),
        kind: req.kind,
        target,
        args: vec![],
        category: req
            .category
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "Custom".into()),
        custom: true,
        default_priority: req.default_priority.unwrap_or(PriorityTier::Pinned),
    };
    guard.custom_items.push(item.clone());
    launcher::save_custom_items(&guard.custom_items_path, &guard.custom_items)?;
    Ok(item)
}

#[tauri::command]
fn remove_custom_launcher_item(id: String, state: State<'_, SharedState>) -> Result<(), String> {
    let mut guard = state.lock().unwrap();
    guard.custom_items.retain(|item| item.id != id);
    launcher::save_custom_items(&guard.custom_items_path, &guard.custom_items)
}

#[tauri::command]
async fn launch_item(
    item: LauncherItem,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<ManagedWindow, String> {
    match item.kind {
        LaunchTargetKind::BuiltInTool | LaunchTargetKind::WebView => {
            let rule_key = persistence::normalize_rule_key("FloatDeck WebView", Some(&item.target));
            let (id, label, offset_idx, saved_rule) = {
                let mut guard = state.lock().unwrap();
                let id = next_id(&mut guard, "web");
                let label = format!("float-{id}");
                let rule = guard.workspace.window_rules.get(&rule_key).cloned();
                (id, label, guard.next_seq, rule)
            };

            let webview_url = match item.kind {
                LaunchTargetKind::BuiltInTool => WebviewUrl::App(item.target.clone().into()),
                LaunchTargetKind::WebView => {
                    let parsed = item
                        .target
                        .parse()
                        .map_err(|e| format!("Invalid URL '{}': {e}", item.target))?;
                    WebviewUrl::External(parsed)
                }
                LaunchTargetKind::NativeApp => unreachable!(),
            };

            let (w, h) = match item.kind {
                LaunchTargetKind::BuiltInTool => (360.0, 420.0),
                _ => (520.0, 620.0),
            };
            let cascade = ((offset_idx % 6) as f64) * 28.0;
            let priority = saved_rule
                .as_ref()
                .map(|r| r.priority)
                .unwrap_or(item.default_priority);
            let opacity = saved_rule.as_ref().map(|r| r.opacity).unwrap_or(255);

            let win = WebviewWindowBuilder::new(&app, &label, webview_url)
                .title(&item.name)
                .inner_size(w, h)
                .position(120.0 + cascade, 80.0 + cascade)
                .always_on_top(priority.is_topmost())
                .decorations(true)
                .build()
                .map_err(|e| format!("Failed to open floating web window: {e}"))?;

            let hwnd = get_window_hwnd(&win).unwrap_or(0);
            if hwnd != 0 && opacity < 255 {
                let _ = win32::set_window_opacity(hwnd, opacity);
            }

            let managed = ManagedWindow {
                id: id.clone(),
                label: Some(label.clone()),
                hwnd,
                pid: std::process::id(),
                title: item.name.clone(),
                process_name: "FloatDeck WebView".into(),
                kind: WindowKind::Web,
                priority,
                hidden_to_bubble: false,
                opacity,
                click_through: false,
                url: Some(item.target.clone()),
            };

            {
                let mut guard = state.lock().unwrap();
                guard.managed.insert(id, managed.clone());
            }

            let app_clone = app.clone();
            let state_clone = Arc::clone(state.inner());
            win.on_window_event(move |event| {
                if matches!(event, tauri::WindowEvent::Destroyed) {
                    reconcile_and_sort_managed(&app_clone, &state_clone);
                    emit_state_changed(&app_clone);
                }
            });

            reconcile_and_sort_managed(&app, state.inner());
            emit_state_changed(&app);
            Ok(managed)
        }
        LaunchTargetKind::NativeApp => {
            let managed_hwnds: Vec<isize> = {
                let guard = state.lock().unwrap();
                guard.managed.values().map(|w| w.hwnd).collect()
            };
            let before_hwnds: HashSet<isize> =
                win32::enumerate_open_windows(std::process::id(), &managed_hwnds)
                    .into_iter()
                    .map(|w| w.hwnd)
                    .collect();

            let launched_pid = win32::launch_native_target(&item.target, &item.args)?;
            let self_pid = std::process::id();

            let matched = tauri::async_runtime::spawn_blocking(move || {
                for _ in 0..24 {
                    std::thread::sleep(std::time::Duration::from_millis(140));
                    let open = win32::enumerate_open_windows(self_pid, &managed_hwnds);
                    if let Some(pid) = launched_pid {
                        if let Some(found) = open.iter().find(|w| w.pid == pid && !w.already_managed)
                        {
                            return Some(found.clone());
                        }
                    }
                    if let Some(new_win) = open
                        .into_iter()
                        .find(|w| !before_hwnds.contains(&w.hwnd) && !w.already_managed)
                    {
                        return Some(new_win);
                    }
                }
                None
            })
            .await
            .map_err(|e| format!("Failed waiting for launched app window: {e}"))?;

            let found = matched.ok_or_else(|| {
                format!(
                    "'{}' launched, but no new top-level window appeared in time. Use 'Attach Open Window' to pull it into FloatDeck.",
                    item.name
                )
            })?;

            let rule_key = persistence::normalize_rule_key(&found.process_name, None);
            let (id, saved_rule) = {
                let mut guard = state.lock().unwrap();
                let id = next_id(&mut guard, "nat");
                let rule = guard.workspace.window_rules.get(&rule_key).cloned();
                (id, rule)
            };

            let priority = saved_rule
                .as_ref()
                .map(|r| r.priority)
                .unwrap_or(item.default_priority);
            let opacity = saved_rule.as_ref().map(|r| r.opacity).unwrap_or(255);

            let _ = win32::set_priority_tier(found.hwnd, priority);
            if opacity < 255 {
                let _ = win32::set_window_opacity(found.hwnd, opacity);
            }

            let managed = ManagedWindow {
                id: id.clone(),
                label: None,
                hwnd: found.hwnd,
                pid: found.pid,
                title: found.title,
                process_name: found.process_name,
                kind: WindowKind::Native,
                priority,
                hidden_to_bubble: false,
                opacity,
                click_through: false,
                url: None,
            };

            {
                let mut guard = state.lock().unwrap();
                guard.managed.insert(id, managed.clone());
            }

            reconcile_and_sort_managed(&app, state.inner());
            emit_state_changed(&app);
            Ok(managed)
        }
    }
}

#[tauri::command]
fn attach_desktop_window(
    hwnd: isize,
    priority: Option<PriorityTier>,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<ManagedWindow, String> {
    if !win32::is_valid_window(hwnd) {
        return Err("Selected window is no longer valid".into());
    }

    let title = win32::get_window_title_by_raw(hwnd);
    let (pid, process_name) = win32::get_process_info_by_raw(hwnd);
    let rule_key = persistence::normalize_rule_key(&process_name, None);

    let (id, tier, opacity) = {
        let mut guard = state.lock().unwrap();
        if let Some(existing) = guard.managed.values().find(|w| w.hwnd == hwnd).cloned() {
            return Ok(existing);
        }
        let rule = guard.workspace.window_rules.get(&rule_key).cloned();
        let id = next_id(&mut guard, "nat");
        let tier = rule
            .as_ref()
            .map(|r| r.priority)
            .or(priority)
            .unwrap_or(PriorityTier::Pinned);
        let opacity = rule.as_ref().map(|r| r.opacity).unwrap_or(255);
        (id, tier, opacity)
    };

    let _ = win32::set_priority_tier(hwnd, tier);
    if opacity < 255 {
        let _ = win32::set_window_opacity(hwnd, opacity);
    }

    let managed = ManagedWindow {
        id: id.clone(),
        label: None,
        hwnd,
        pid,
        title: if title.is_empty() {
            process_name.clone()
        } else {
            title
        },
        process_name,
        kind: WindowKind::Native,
        priority: tier,
        hidden_to_bubble: false,
        opacity,
        click_through: false,
        url: None,
    };

    {
        let mut guard = state.lock().unwrap();
        guard.managed.insert(id, managed.clone());
    }

    reconcile_and_sort_managed(&app, state.inner());
    emit_state_changed(&app);
    Ok(managed)
}

#[tauri::command]
fn set_window_priority(
    id: String,
    priority: PriorityTier,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    match target.kind {
        WindowKind::Native => {
            win32::set_priority_tier(target.hwnd, priority)?;
        }
        WindowKind::Web | WindowKind::StickyShot => {
            if let Some(label) = &target.label {
                if let Some(win) = app.get_webview_window(label) {
                    win.set_always_on_top(priority.is_topmost())
                        .map_err(|e| format!("Failed to update webview priority: {e}"))?;
                }
            }
        }
    }

    {
        let mut guard = state.lock().unwrap();
        let mut rule_update = None;
        if let Some(entry) = guard.managed.get_mut(&id) {
            entry.priority = priority;
            if !matches!(entry.kind, WindowKind::StickyShot) {
                let key = persistence::normalize_rule_key(&entry.process_name, entry.url.as_deref());
                rule_update = Some((key, entry.priority, entry.opacity));
            }
        }
        if let Some((key, prio, op)) = rule_update {
            persistence::update_window_rule(&mut guard.workspace, key, prio, op);
            persist_workspace_locked(&guard);
        }
    }

    reconcile_and_sort_managed(&app, state.inner());
    emit_state_changed(&app);
    Ok(())
}

#[tauri::command]
fn toggle_window_hidden(
    id: String,
    hidden: bool,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    match target.kind {
        WindowKind::Native => {
            win32::set_window_hidden(target.hwnd, hidden)?;
        }
        WindowKind::Web | WindowKind::StickyShot => {
            if let Some(label) = &target.label {
                if let Some(win) = app.get_webview_window(label) {
                    if hidden {
                        win.hide()
                            .map_err(|e| format!("Failed to hide window: {e}"))?;
                    } else {
                        win.show()
                            .map_err(|e| format!("Failed to show window: {e}"))?;
                        let _ = win.unminimize();
                        let _ = win.set_focus();
                    }
                }
            }
        }
    }

    {
        let mut guard = state.lock().unwrap();
        if let Some(entry) = guard.managed.get_mut(&id) {
            entry.hidden_to_bubble = hidden;
        }
    }

    reconcile_and_sort_managed(&app, state.inner());
    emit_state_changed(&app);
    Ok(())
}

#[tauri::command]
fn focus_managed_window(
    id: String,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    if target.hidden_to_bubble {
        return toggle_window_hidden(id, false, app, state);
    }

    match target.kind {
        WindowKind::Native => win32::focus_window(target.hwnd),
        WindowKind::Web | WindowKind::StickyShot => {
            if let Some(label) = &target.label {
                if let Some(win) = app.get_webview_window(label) {
                    let _ = win.unminimize();
                    let _ = win.show();
                    win.set_focus()
                        .map_err(|e| format!("Failed to focus web window: {e}"))?;
                }
            }
            Ok(())
        }
    }
}

#[tauri::command]
fn set_window_opacity(
    id: String,
    opacity: u8,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let clamped = opacity.clamp(70, 255);
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    if target.hwnd != 0 {
        win32::set_window_opacity(target.hwnd, clamped)?;
    }

    {
        let mut guard = state.lock().unwrap();
        let mut rule_update = None;
        if let Some(entry) = guard.managed.get_mut(&id) {
            entry.opacity = clamped;
            if !matches!(entry.kind, WindowKind::StickyShot) {
                let key = persistence::normalize_rule_key(&entry.process_name, entry.url.as_deref());
                rule_update = Some((key, entry.priority, entry.opacity));
            }
        }
        if let Some((key, prio, op)) = rule_update {
            persistence::update_window_rule(&mut guard.workspace, key, prio, op);
            persist_workspace_locked(&guard);
        }
    }
    emit_state_changed(&app);
    Ok(())
}

#[tauri::command]
fn set_window_click_through(
    id: String,
    enabled: bool,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    match target.kind {
        WindowKind::Native => {
            win32::set_window_click_through(target.hwnd, enabled, target.opacity)?;
        }
        WindowKind::Web | WindowKind::StickyShot => {
            if let Some(label) = &target.label {
                if let Some(win) = app.get_webview_window(label) {
                    win.set_ignore_cursor_events(enabled)
                        .map_err(|e| format!("Failed to toggle click-through: {e}"))?;
                }
            }
        }
    }

    {
        let mut guard = state.lock().unwrap();
        if let Some(entry) = guard.managed.get_mut(&id) {
            entry.click_through = enabled;
        }
    }
    emit_state_changed(&app);
    Ok(())
}

#[tauri::command]
fn snap_window(
    id: String,
    preset: SnapPreset,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    if target.hidden_to_bubble {
        toggle_window_hidden(id.clone(), false, app.clone(), state.clone())?;
    }

    if target.hwnd != 0 {
        win32::snap_window_to_preset(target.hwnd, preset)?;
    }
    reconcile_and_sort_managed(&app, state.inner());
    Ok(())
}

#[tauri::command]
fn untrack_or_close_window(
    id: String,
    close_app: bool,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<(), String> {
    let removed = {
        let mut guard = state.lock().unwrap();
        guard.managed.remove(&id)
    };

    if let Some(w) = removed {
        match w.kind {
            WindowKind::Native => {
                if w.hidden_to_bubble {
                    let _ = win32::set_window_hidden(w.hwnd, false);
                }
                if w.click_through {
                    let _ = win32::set_window_click_through(w.hwnd, false, 255);
                }
                if w.opacity < 255 {
                    let _ = win32::set_window_opacity(w.hwnd, 255);
                }
                if close_app {
                    let _ = win32::close_native_window(w.hwnd);
                }
            }
            WindowKind::Web | WindowKind::StickyShot => {
                if let Some(label) = &w.label {
                    if let Some(win) = app.get_webview_window(label) {
                        if close_app {
                            let _ = win.close();
                        } else {
                            if w.click_through {
                                let _ = win.set_ignore_cursor_events(false);
                            }
                            if w.hidden_to_bubble {
                                let _ = win.show();
                            }
                        }
                    }
                }
            }
        }
    }

    emit_state_changed(&app);
    Ok(())
}

async fn perform_window_capture(
    target: ManagedWindow,
    app: &AppHandle,
    state: &SharedState,
) -> Result<ScreenshotRecord, String> {
    if target.hidden_to_bubble {
        return Err(
            "Window is collapsed in the bubble — restore it first to take a screenshot".into(),
        );
    }
    let dir = {
        let guard = state.lock().unwrap();
        guard.screenshots_dir.clone()
    };

    let hwnd = target.hwnd;
    let id = target.id.clone();
    let title = target.title.clone();

    let record = tauri::async_runtime::spawn_blocking(move || {
        screenshot::capture_window_png(hwnd, &id, &title, &dir)
    })
    .await
    .map_err(|e| format!("Capture task failed: {e}"))??;

    {
        let mut guard = state.lock().unwrap();
        guard.screenshots.insert(0, record.clone());
        guard.screenshots.truncate(20);
    }

    let _ = app.emit("floatdeck://screenshot-taken", &record);
    Ok(record)
}

#[tauri::command]
async fn capture_window_screenshot(
    id: String,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<ScreenshotRecord, String> {
    let target = {
        let guard = state.lock().unwrap();
        guard
            .managed
            .get(&id)
            .cloned()
            .ok_or_else(|| "Managed window not found".to_string())?
    };

    perform_window_capture(target, &app, state.inner()).await
}

#[tauri::command]
fn list_screenshots(state: State<'_, SharedState>) -> Vec<ScreenshotRecord> {
    let guard = state.lock().unwrap();
    guard.screenshots.clone()
}

#[tauri::command]
fn pin_screenshot_window(
    req: SnapshotPinRequest,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<ManagedWindow, String> {
    let (id, label, cascade) = {
        let mut guard = state.lock().unwrap();
        let id = next_id(&mut guard, "sticky");
        let label = format!("float-{id}");
        let cascade = ((guard.next_seq % 5) as f64) * 24.0;
        guard.sticky_payloads.insert(label.clone(), req.clone());
        (id, label, cascade)
    };

    let aspect = (req.height.max(1) as f64) / (req.width.max(1) as f64);
    let target_w = 340.0_f64;
    let target_h = (target_w * aspect + 34.0).clamp(160.0, 520.0);

    let win = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("sticky.html".into()))
        .title(format!("Snap: {}", req.title))
        .inner_size(target_w, target_h)
        .position(160.0 + cascade, 110.0 + cascade)
        .always_on_top(true)
        .decorations(false)
        .build()
        .map_err(|e| format!("Failed to open floating snapshot window: {e}"))?;

    let hwnd = get_window_hwnd(&win).unwrap_or(0);
    let managed = ManagedWindow {
        id: id.clone(),
        label: Some(label.clone()),
        hwnd,
        pid: std::process::id(),
        title: format!("Snap: {}", req.title),
        process_name: "Pinned Shot".into(),
        kind: WindowKind::StickyShot,
        priority: PriorityTier::High,
        hidden_to_bubble: false,
        opacity: 255,
        click_through: false,
        url: None,
    };

    {
        let mut guard = state.lock().unwrap();
        guard.managed.insert(id, managed.clone());
    }

    let app_clone = app.clone();
    let state_clone = Arc::clone(state.inner());
    let label_cleanup = label.clone();
    win.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            {
                let mut guard = state_clone.lock().unwrap();
                guard.sticky_payloads.remove(&label_cleanup);
            }
            reconcile_and_sort_managed(&app_clone, &state_clone);
            emit_state_changed(&app_clone);
        }
    });

    reconcile_and_sort_managed(&app, state.inner());
    emit_state_changed(&app);
    Ok(managed)
}

#[tauri::command]
fn get_sticky_payload(
    label: String,
    state: State<'_, SharedState>,
) -> Result<(String, String), String> {
    let payload = {
        let guard = state.lock().unwrap();
        guard
            .sticky_payloads
            .get(&label)
            .cloned()
            .ok_or_else(|| "Snapshot payload not found".to_string())?
    };
    let data_url = screenshot::load_image_as_data_url(&payload.file_path)?;
    Ok((payload.title, data_url))
}

#[tauri::command]
fn open_screenshots_folder(state: State<'_, SharedState>) -> Result<(), String> {
    let dir = {
        let guard = state.lock().unwrap();
        guard.screenshots_dir.clone()
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("Failed to create folder: {e}"))?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("Failed to open Explorer: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn set_hub_expanded(
    expanded: bool,
    app: AppHandle,
    state: State<'_, SharedState>,
) -> Result<bool, String> {
    apply_hub_size_and_clamp(&app, expanded)?;
    {
        let mut guard = state.lock().unwrap();
        guard.hub_expanded = expanded;
    }
    snapshot_overlay_positions_and_save(&app, state.inner());
    let _ = app.emit("floatdeck://hub-mode", expanded);
    Ok(expanded)
}

#[tauri::command]
fn snap_hub_to_edge(app: AppHandle, state: State<'_, SharedState>) -> Result<(), String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main hub window not found".to_string())?;
    #[cfg(windows)]
    if let Some(hub_hwnd) = get_window_hwnd(&win) {
        let work = win32::get_monitor_work_area(hub_hwnd);
        let size = win.outer_size().unwrap_or(tauri::PhysicalSize::new(64, 64));
        let scale = win.scale_factor().unwrap_or(1.0);
        let margin = (18.0 * scale).round() as i32;
        let x = (work.right - size.width as i32 - margin).max(work.left + margin);
        let y = (work.top + margin).max(work.top);
        win.set_position(PhysicalPosition::new(x, y))
            .map_err(|e| format!("Failed to snap hub: {e}"))?;
        snapshot_overlay_positions_and_save(&app, state.inner());
        return Ok(());
    }
    let _ = win.set_position(LogicalPosition::new(40.0, 40.0));
    Ok(())
}

fn setup_tray(app: &AppHandle, state: SharedState) {
    if let (Ok(toggle_item), Ok(snap_item), Ok(restore_item), Ok(quit_item)) = (
        MenuItem::with_id(app, "tray_toggle", "Expand / Collapse Bubble", true, None::<&str>),
        MenuItem::with_id(app, "tray_snap", "Move Bubble to Corner", true, None::<&str>),
        MenuItem::with_id(
            app,
            "tray_restore",
            "Panic Restore All (Alt+Shift+R)",
            true,
            None::<&str>,
        ),
        MenuItem::with_id(app, "tray_quit", "Quit FloatDeck", true, None::<&str>),
    ) {
        if let Ok(menu) =
            Menu::with_items(app, &[&toggle_item, &snap_item, &restore_item, &quit_item])
        {
            let state_menu = Arc::clone(&state);
            let mut builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip(format!("FloatDeck v{APP_VERSION} — {APP_AUTHOR} · {APP_TEAM}"))
                .show_menu_on_left_click(false);
            if let Some(icon) = app.default_window_icon() {
                builder = builder.icon(icon.clone());
            }
            let _ = builder
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        let next = {
                            let guard = state_menu.lock().unwrap();
                            !guard.hub_expanded
                        };
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                        if apply_hub_size_and_clamp(app, next).is_ok() {
                            state_menu.lock().unwrap().hub_expanded = next;
                            let _ = app.emit("floatdeck://hub-mode", next);
                        }
                    }
                })
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "tray_toggle" => {
                        let next = {
                            let guard = state.lock().unwrap();
                            !guard.hub_expanded
                        };
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                        }
                        if apply_hub_size_and_clamp(app, next).is_ok() {
                            state.lock().unwrap().hub_expanded = next;
                            let _ = app.emit("floatdeck://hub-mode", next);
                        }
                    }
                    "tray_snap" => {
                        let shared = app.state::<SharedState>();
                        let _ = snap_hub_to_edge(app.clone(), shared);
                    }
                    "tray_restore" => {
                        panic_restore_all(app, &state);
                    }
                    "tray_quit" => {
                        perform_quit(app, &state);
                    }
                    _ => {}
                })
                .build(app);
        }
    }
}

pub fn run() {
    let state: SharedState = Arc::new(Mutex::new(AppState {
        managed: HashMap::new(),
        custom_items: Vec::new(),
        start_menu_items: Vec::new(),
        screenshots: Vec::new(),
        sticky_payloads: HashMap::new(),
        tab_icon_hwnds: HashMap::new(),
        shortcuts: Vec::new(),
        workspace: WorkspaceState::default(),
        next_seq: 0,
        hub_expanded: false,
        shutting_down: false,
        screenshots_dir: PathBuf::from("screenshots"),
        custom_items_path: PathBuf::from("custom_items.json"),
        workspace_path: PathBuf::from("workspace_state.json"),
    }));

    let state_setup = Arc::clone(&state);
    let state_run = Arc::clone(&state);

    let app = tauri::Builder::default()
        // Must be registered first so secondary launches focus the existing instance.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
            if apply_hub_size_and_clamp(app, true).is_ok() {
                let shared = app.state::<SharedState>();
                shared.lock().unwrap().hub_expanded = true;
                let _ = app.emit("floatdeck://hub-mode", true);
            }
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let toggle_shortcut =
                        Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::Space);
                    let snap_shortcut =
                        Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyS);
                    let panic_shortcut =
                        Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyR);

                    let shared = app.state::<SharedState>();
                    if shortcut == &toggle_shortcut {
                        let next = !shared.lock().unwrap().hub_expanded;
                        if apply_hub_size_and_clamp(app, next).is_ok() {
                            shared.lock().unwrap().hub_expanded = next;
                            let _ = app.emit("floatdeck://hub-mode", next);
                        }
                    } else if shortcut == &snap_shortcut {
                        let list = reconcile_and_sort_managed(app, shared.inner());
                        if let Some(target) = list.into_iter().find(|w| !w.hidden_to_bubble) {
                            let app_clone = app.clone();
                            let st_clone = Arc::clone(shared.inner());
                            tauri::async_runtime::spawn(async move {
                                let _ = perform_window_capture(target, &app_clone, &st_clone).await;
                            });
                        }
                    } else if shortcut == &panic_shortcut {
                        panic_restore_all(app, shared.inner());
                    }
                })
                .build(),
        )
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            get_quit_impact,
            quit_floatdeck,
            panic_restore_windows,
            list_tab_float_icons,
            spawn_tab_float_icon,
            remove_tab_float_icon,
            get_tab_float_icon_payload,
            activate_tab_float_icon,
            list_managed_windows,
            list_desktop_windows,
            get_launcher_items,
            add_custom_launcher_item,
            remove_custom_launcher_item,
            launch_item,
            attach_desktop_window,
            set_window_priority,
            toggle_window_hidden,
            focus_managed_window,
            set_window_opacity,
            set_window_click_through,
            snap_window,
            untrack_or_close_window,
            capture_window_screenshot,
            list_screenshots,
            pin_screenshot_window,
            get_sticky_payload,
            open_screenshots_folder,
            set_hub_expanded,
            snap_hub_to_edge,
        ])
        .setup(move |app| {
            let app_data = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let shots_dir = app_data.join("screenshots");
            let custom_path = app_data.join("custom_items.json");
            let workspace_path = app_data.join("workspace_state.json");
            let custom_items = launcher::load_custom_items(&custom_path);
            let workspace = persistence::load_workspace_state(&workspace_path);
            let saved_hub_pos = (workspace.hub_x, workspace.hub_y);
            let saved_tab_icons = workspace.tab_icons.clone();

            {
                let mut guard = state_setup.lock().unwrap();
                guard.screenshots_dir = shots_dir.clone();
                guard.custom_items_path = custom_path;
                guard.workspace_path = workspace_path;
                guard.custom_items = custom_items;
                guard.workspace = workspace;
            }

            // Restore main bubble coordinates if still on a connected monitor; else snap to corner
            let restored_hub = match saved_hub_pos {
                (Some(x), Some(y)) if win32::is_point_on_any_monitor(x, y) => {
                    if let Some(win) = app.get_webview_window("main") {
                        win.set_position(PhysicalPosition::new(x, y)).is_ok()
                    } else {
                        false
                    }
                }
                _ => false,
            };
            if !restored_hub {
                let shared = app.state::<SharedState>();
                let _ = snap_hub_to_edge(app.handle().clone(), shared);
            }

            // Respawn saved detached HUD tab icons
            for saved in saved_tab_icons {
                let _ = spawn_tab_icon_internal(
                    saved.tab,
                    saved.x,
                    saved.y,
                    app.handle(),
                    &state_setup,
                );
            }

            // Load Start Menu shortcuts in background without blocking UI startup
            let app_handle_scan = app.handle().clone();
            let state_scan = Arc::clone(&state_setup);
            std::thread::spawn(move || {
                let items = launcher::discover_start_menu_apps();
                {
                    let mut guard = state_scan.lock().unwrap();
                    guard.start_menu_items = items;
                }
                let _ = app_handle_scan.emit("floatdeck://launcher-updated", ());
            });

            // Reload saved PNG screenshots from disk in background
            let app_handle_shots = app.handle().clone();
            let state_shots = Arc::clone(&state_setup);
            std::thread::spawn(move || {
                let loaded = screenshot::load_saved_screenshots(&shots_dir, 20);
                if !loaded.is_empty() {
                    let mut guard = state_shots.lock().unwrap();
                    let existing_files: HashSet<String> =
                        guard.screenshots.iter().map(|s| s.file_name.clone()).collect();
                    for rec in loaded {
                        if !existing_files.contains(&rec.file_name) {
                            guard.screenshots.push(rec);
                        }
                    }
                    guard.screenshots.truncate(20);
                    drop(guard);
                    let _ = app_handle_shots.emit("floatdeck://screenshots-updated", ());
                }
            });

            // Register global shortcuts and record registration status
            let specs = [
                (
                    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::Space),
                    "Alt+Shift+Space",
                    "Toggle HUD",
                ),
                (
                    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyS),
                    "Alt+Shift+S",
                    "Capture Top Window",
                ),
                (
                    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyR),
                    "Alt+Shift+R",
                    "Panic Restore All",
                ),
            ];
            let mut shortcut_statuses = Vec::new();
            for (sc, combo, action) in specs {
                let ok = app.global_shortcut().register(sc).is_ok();
                shortcut_statuses.push(ShortcutStatus {
                    combo: combo.into(),
                    action: action.into(),
                    registered: ok,
                });
            }
            {
                let mut guard = state_setup.lock().unwrap();
                guard.shortcuts = shortcut_statuses;
            }

            setup_tray(app.handle(), Arc::clone(&state_setup));

            // Reactive OS window event listener (~0% idle CPU)
            let app_handle_hook = app.handle().clone();
            let state_hook = Arc::clone(&state_setup);
            win32::start_win_event_listener(move |evt| match evt {
                WinHookEvent::ForegroundChanged => {
                    let stack_pairs: Vec<(isize, PriorityTier)> = {
                        let guard = state_hook.lock().unwrap();
                        guard
                            .managed
                            .values()
                            .filter(|w| !w.hidden_to_bubble && w.priority.is_topmost())
                            .map(|w| (w.hwnd, w.priority))
                            .collect()
                    };
                    let overlays = get_overlay_hwnds(&app_handle_hook, &state_hook);
                    if !stack_pairs.is_empty() || !overlays.is_empty() {
                        win32::enforce_priority_stack(&overlays, &stack_pairs);
                    }
                }
                WinHookEvent::WindowDestroyed(hwnd) => {
                    let removed = {
                        let mut guard = state_hook.lock().unwrap();
                        let before = guard.managed.len();
                        guard.managed.retain(|_, w| w.hwnd != hwnd);
                        guard.managed.len() != before
                    };
                    if removed {
                        emit_state_changed(&app_handle_hook);
                    }
                }
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building FloatDeck");

    app.run(move |app_handle, event| {
        if matches!(event, RunEvent::Exit) {
            let already_saved = state_run.lock().unwrap().shutting_down;
            if !already_saved {
                snapshot_overlay_positions_and_save(app_handle, &state_run);
            }
            restore_all_on_exit(&state_run);
        }
    });
}
