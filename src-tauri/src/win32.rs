use crate::models::{OpenDesktopWindow, PriorityTier, SnapPreset};

#[derive(Debug, Clone)]
pub enum WinHookEvent {
    ForegroundChanged,
    WindowDestroyed(isize),
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::mpsc::Sender;
    use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetAncestor, GetMessageW, GetWindowLongPtrW, GetWindowRect,
        GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, EVENT_OBJECT_DESTROY, EVENT_SYSTEM_FOREGROUND, GA_ROOT,
        GWL_EXSTYLE, HWND_NOTOPMOST, HWND_TOPMOST, LWA_ALPHA, MSG, OBJID_WINDOW, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW,
        SW_SHOWNORMAL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_EX_APPWINDOW,
        WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    use windows::core::PCWSTR;

    static HOOK_TX: OnceLock<Sender<WinHookEvent>> = OnceLock::new();

    #[inline]
    pub fn to_hwnd(raw: isize) -> HWND {
        HWND(raw as *mut c_void)
    }

    #[inline]
    pub fn from_hwnd(hwnd: HWND) -> isize {
        hwnd.0 as isize
    }

    pub fn is_valid_window(hwnd_raw: isize) -> bool {
        if hwnd_raw == 0 {
            return false;
        }
        unsafe { IsWindow(to_hwnd(hwnd_raw)).as_bool() }
    }

    pub fn is_minimized(hwnd_raw: isize) -> bool {
        if !is_valid_window(hwnd_raw) {
            return false;
        }
        unsafe { IsIconic(to_hwnd(hwnd_raw)).as_bool() }
    }

    pub fn get_window_title(hwnd: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let written = GetWindowTextW(hwnd, &mut buf);
            String::from_utf16_lossy(&buf[..written as usize])
        }
    }

    pub fn get_process_info(hwnd: HWND) -> (u32, String) {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 {
                return (0, String::from("unknown"));
            }
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return (pid, String::from("system"));
            };
            let mut buf = vec![0u16; 512];
            let mut len = buf.len() as u32;
            let name = if QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok()
            {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                Path::new(&full)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or(full)
            } else {
                String::from("unknown")
            };
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            (pid, name)
        }
    }

    fn is_cloaked(hwnd: HWND) -> bool {
        unsafe {
            let mut cloaked: u32 = 0;
            let res = DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut _ as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            );
            res.is_ok() && cloaked != 0
        }
    }

    pub fn get_extended_bounds(hwnd_raw: isize) -> Result<(i32, i32, i32, i32), String> {
        let hwnd = to_hwnd(hwnd_raw);
        if !is_valid_window(hwnd_raw) {
            return Err("Window handle is no longer valid".into());
        }
        unsafe {
            let mut rect = RECT::default();
            let dwm_ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                &mut rect as *mut _ as *mut c_void,
                std::mem::size_of::<RECT>() as u32,
            )
            .is_ok();
            if !dwm_ok {
                GetWindowRect(hwnd, &mut rect)
                    .map_err(|e| format!("Failed to read window rect: {e}"))?;
            }
            Ok((rect.left, rect.top, rect.right, rect.bottom))
        }
    }

    struct EnumContext {
        self_pid: u32,
        managed_hwnds: Vec<isize>,
        results: Vec<OpenDesktopWindow>,
    }

    unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut EnumContext);
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        if GetAncestor(hwnd, GA_ROOT) != hwnd {
            return BOOL(1);
        }
        if is_cloaked(hwnd) {
            return BOOL(1);
        }

        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 && (ex_style & WS_EX_APPWINDOW.0) == 0 {
            return BOOL(1);
        }

        let title = get_window_title(hwnd);
        if title.trim().is_empty()
            || title == "Program Manager"
            || title == "Windows Input Experience"
        {
            return BOOL(1);
        }

        let (pid, process_name) = get_process_info(hwnd);
        if pid == 0 || pid == ctx.self_pid {
            return BOOL(1);
        }

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            if w <= 1 || h <= 1 {
                return BOOL(1);
            }
        }

        let hwnd_raw = from_hwnd(hwnd);
        ctx.results.push(OpenDesktopWindow {
            hwnd: hwnd_raw,
            pid,
            title,
            process_name,
            already_managed: ctx.managed_hwnds.contains(&hwnd_raw),
        });

        BOOL(1)
    }

    pub fn enumerate_open_windows(
        self_pid: u32,
        managed_hwnds: &[isize],
    ) -> Vec<OpenDesktopWindow> {
        let mut ctx = EnumContext {
            self_pid,
            managed_hwnds: managed_hwnds.to_vec(),
            results: Vec::new(),
        };
        unsafe {
            let _ = EnumWindows(
                Some(enum_windows_proc),
                LPARAM(&mut ctx as *mut EnumContext as isize),
            );
        }
        ctx.results
    }

    pub fn launch_native_target(target: &str, args: &[String]) -> Result<Option<u32>, String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Target path or command cannot be empty".into());
        }

        let is_shell_or_lnk = trimmed.to_lowercase().ends_with(".lnk")
            || trimmed.starts_with("ms-")
            || trimmed.starts_with("shell:");

        if !is_shell_or_lnk {
            if let Ok(child) = std::process::Command::new(trimmed).args(args).spawn() {
                return Ok(Some(child.id()));
            }
        }

        let wide_target: Vec<u16> = trimmed.encode_utf16().chain(std::iter::once(0)).collect();
        let joined_args = args.join(" ");
        let wide_args: Vec<u16> = joined_args.encode_utf16().chain(std::iter::once(0)).collect();
        let verb: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();

        unsafe {
            let res = ShellExecuteW(
                HWND::default(),
                PCWSTR(verb.as_ptr()),
                PCWSTR(wide_target.as_ptr()),
                if joined_args.is_empty() {
                    PCWSTR::null()
                } else {
                    PCWSTR(wide_args.as_ptr())
                },
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if (res.0 as isize) <= 32 {
                return Err(format!("Failed to launch '{trimmed}' (ShellExecute code {})", res.0 as isize));
            }
        }
        Ok(None)
    }

    pub fn set_priority_tier(hwnd_raw: isize, tier: PriorityTier) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Err("Target window no longer exists".into());
        }
        let insert_after = if tier.is_topmost() {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        unsafe {
            SetWindowPos(
                to_hwnd(hwnd_raw),
                insert_after,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
            .map_err(|e| {
                format!(
                    "Failed to update top priority (target window may be elevated/Admin under Windows UIPI): {e}"
                )
            })
        }
    }

    /// Re-asserts topmost stacking order:
    /// Pinned (Tier 1) sits below High (Tier 2), and all FloatDeck overlay bubbles sit above all.
    pub fn enforce_priority_stack(overlay_hwnds: &[isize], items: &[(isize, PriorityTier)]) {
        unsafe {
            // Apply Pinned first, then High so High rises above Pinned in HWND_TOPMOST band.
            for tier in [PriorityTier::Pinned, PriorityTier::High] {
                for &(hwnd_raw, item_tier) in items {
                    if item_tier == tier && is_valid_window(hwnd_raw) {
                        let _ = SetWindowPos(
                            to_hwnd(hwnd_raw),
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
            }
            for &overlay in overlay_hwnds {
                if is_valid_window(overlay) {
                    let _ = SetWindowPos(
                        to_hwnd(overlay),
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }

    pub fn set_window_hidden(hwnd_raw: isize, hidden: bool) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Err("Target window no longer exists".into());
        }
        let hwnd = to_hwnd(hwnd_raw);
        unsafe {
            if hidden {
                let _ = ShowWindow(hwnd, SW_HIDE);
            } else {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
        Ok(())
    }

    pub fn focus_window(hwnd_raw: isize) -> Result<(), String> {
        set_window_hidden(hwnd_raw, false)
    }

    pub fn set_window_opacity(hwnd_raw: isize, opacity: u8) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Err("Target window no longer exists".into());
        }
        let hwnd = to_hwnd(hwnd_raw);
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if opacity < 255 {
                if (ex_style & WS_EX_LAYERED.0) == 0 {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex_style | WS_EX_LAYERED.0) as isize);
                }
                SetLayeredWindowAttributes(hwnd, COLORREF(0), opacity, LWA_ALPHA)
                    .map_err(|e| format!("Failed to set opacity: {e}"))?;
            } else {
                // Keep WS_EX_LAYERED only if click-through is enabled, otherwise restore clean style
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                if (ex_style & WS_EX_TRANSPARENT.0) == 0 && (ex_style & WS_EX_LAYERED.0) != 0 {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex_style & !WS_EX_LAYERED.0) as isize);
                }
            }
        }
        Ok(())
    }

    pub fn set_window_click_through(
        hwnd_raw: isize,
        enabled: bool,
        current_opacity: u8,
    ) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Err("Target window no longer exists".into());
        }
        let hwnd = to_hwnd(hwnd_raw);
        unsafe {
            let mut ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            if enabled {
                ex_style |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), current_opacity, LWA_ALPHA);
            } else {
                ex_style &= !WS_EX_TRANSPARENT.0;
                if current_opacity == 255 {
                    ex_style &= !WS_EX_LAYERED.0;
                }
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style as isize);
            }
            let _ = SetWindowPos(
                hwnd,
                HWND::default(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        Ok(())
    }

    pub fn is_point_on_any_monitor(x: i32, y: i32) -> bool {
        unsafe {
            use windows::Win32::Foundation::POINT;
            use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
            !MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_invalid()
        }
    }

    pub fn get_monitor_work_area(hwnd_raw: isize) -> RECT {
        unsafe {
            let monitor = MonitorFromWindow(to_hwnd(hwnd_raw), MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcWork
            } else {
                RECT {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                }
            }
        }
    }

    pub fn snap_window_to_preset(hwnd_raw: isize, preset: SnapPreset) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Err("Target window no longer exists".into());
        }
        let hwnd = to_hwnd(hwnd_raw);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
        }
        let work = get_monitor_work_area(hwnd_raw);
        let work_w = (work.right - work.left).max(400);
        let work_h = (work.bottom - work.top).max(300);
        let pad = 16;

        let (x, y, w, h) = match preset {
            SnapPreset::MiniTopRight => {
                let w = (work_w / 3).clamp(360, 520);
                let h = (work_h / 2 - pad * 2).clamp(280, 440);
                (work.right - w - pad, work.top + pad, w, h)
            }
            SnapPreset::MiniBottomRight => {
                let w = (work_w / 3).clamp(360, 520);
                let h = (work_h / 2 - pad * 2).clamp(280, 440);
                (work.right - w - pad, work.bottom - h - pad, w, h)
            }
            SnapPreset::FloatingCard => {
                let w = (work_w * 42 / 100).clamp(440, 720);
                let h = (work_h * 68 / 100).clamp(420, 760);
                (work.right - w - pad * 2, work.top + (work_h - h) / 2, w, h)
            }
            SnapPreset::SideStripLeft => {
                let w = (work_w / 4).clamp(320, 480);
                (work.left + pad, work.top + pad, w, work_h - pad * 2)
            }
            SnapPreset::SideStripRight => {
                let w = (work_w / 4).clamp(320, 480);
                (work.right - w - pad, work.top + pad, w, work_h - pad * 2)
            }
        };

        unsafe {
            SetWindowPos(
                hwnd,
                HWND::default(),
                x,
                y,
                w,
                h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(|e| format!("Failed to snap window: {e}"))
        }
    }

    pub fn close_native_window(hwnd_raw: isize) -> Result<(), String> {
        if !is_valid_window(hwnd_raw) {
            return Ok(());
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                to_hwnd(hwnd_raw),
                windows::Win32::UI::WindowsAndMessaging::WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
        Ok(())
    }

    pub fn get_window_title_by_raw(hwnd_raw: isize) -> String {
        if !is_valid_window(hwnd_raw) {
            return String::new();
        }
        get_window_title(to_hwnd(hwnd_raw))
    }

    pub fn get_process_info_by_raw(hwnd_raw: isize) -> (u32, String) {
        if !is_valid_window(hwnd_raw) {
            return (0, String::from("unknown"));
        }
        get_process_info(to_hwnd(hwnd_raw))
    }

    unsafe extern "system" fn win_event_callback(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        _id_child: i32,
        _thread: u32,
        _time: u32,
    ) {
        if id_object != OBJID_WINDOW.0 || hwnd.0.is_null() {
            return;
        }
        if let Some(tx) = HOOK_TX.get() {
            let raw = from_hwnd(hwnd);
            if event == EVENT_SYSTEM_FOREGROUND {
                let _ = tx.send(WinHookEvent::ForegroundChanged);
            } else if event == EVENT_OBJECT_DESTROY {
                let _ = tx.send(WinHookEvent::WindowDestroyed(raw));
            }
        }
    }

    pub fn start_win_event_listener<F>(handler: F)
    where
        F: Fn(WinHookEvent) + Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel();
        if HOOK_TX.set(tx).is_err() {
            return;
        }

        std::thread::Builder::new()
            .name("floatdeck-event-dispatch".into())
            .spawn(move || {
                while let Ok(evt) = rx.recv() {
                    handler(evt);
                }
            })
            .ok();

        std::thread::Builder::new()
            .name("floatdeck-winevent-hook".into())
            .spawn(move || unsafe {
                let fg_hook = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(win_event_callback),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                let destroy_hook = SetWinEventHook(
                    EVENT_OBJECT_DESTROY,
                    EVENT_OBJECT_DESTROY,
                    None,
                    Some(win_event_callback),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {}

                if !fg_hook.is_invalid() {
                    let _ = UnhookWinEvent(fg_hook);
                }
                if !destroy_hook.is_invalid() {
                    let _ = UnhookWinEvent(destroy_hook);
                }
            })
            .ok();
    }
}

#[cfg(windows)]
pub use imp::*;

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn is_valid_window(_hwnd_raw: isize) -> bool {
        false
    }
    pub fn is_minimized(_hwnd_raw: isize) -> bool {
        false
    }
    pub fn get_extended_bounds(_hwnd_raw: isize) -> Result<(i32, i32, i32, i32), String> {
        Err("Only supported on Windows".into())
    }
    pub fn enumerate_open_windows(_self_pid: u32, _managed_hwnds: &[isize]) -> Vec<OpenDesktopWindow> {
        Vec::new()
    }
    pub fn launch_native_target(_target: &str, _args: &[String]) -> Result<Option<u32>, String> {
        Err("Only supported on Windows".into())
    }
    pub fn set_priority_tier(_hwnd_raw: isize, _tier: PriorityTier) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn enforce_priority_stack(_overlay_hwnds: &[isize], _items: &[(isize, PriorityTier)]) {}
    pub fn is_point_on_any_monitor(_x: i32, _y: i32) -> bool {
        true
    }
    pub fn set_window_hidden(_hwnd_raw: isize, _hidden: bool) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn focus_window(_hwnd_raw: isize) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn set_window_opacity(_hwnd_raw: isize, _opacity: u8) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn set_window_click_through(
        _hwnd_raw: isize,
        _enabled: bool,
        _current_opacity: u8,
    ) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn snap_window_to_preset(_hwnd_raw: isize, _preset: SnapPreset) -> Result<(), String> {
        Err("Only supported on Windows".into())
    }
    pub fn close_native_window(_hwnd_raw: isize) -> Result<(), String> {
        Ok(())
    }
    pub fn get_window_title_by_raw(_hwnd_raw: isize) -> String {
        String::new()
    }
    pub fn get_process_info_by_raw(_hwnd_raw: isize) -> (u32, String) {
        (0, String::new())
    }
    pub fn start_win_event_listener<F>(_handler: F)
    where
        F: Fn(WinHookEvent) + Send + 'static,
    {
    }
}
