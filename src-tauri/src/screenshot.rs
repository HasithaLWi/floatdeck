use crate::models::ScreenshotRecord;
use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, RgbaImage};
use std::path::Path;

fn build_thumbnail_data_url(img: &RgbaImage) -> Result<String, String> {
    let max_preview_w = 420u32;
    let thumb = if img.width() > max_preview_w {
        let ratio = max_preview_w as f32 / img.width() as f32;
        let thumb_h = ((img.height() as f32) * ratio).round().max(1.0) as u32;
        image::imageops::resize(
            img,
            max_preview_w,
            thumb_h,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img.clone()
    };

    let mut thumb_bytes = Vec::new();
    PngEncoder::new(&mut thumb_bytes)
        .write_image(
            thumb.as_raw(),
            thumb.width(),
            thumb.height(),
            ColorType::Rgba8.into(),
        )
        .map_err(|e| format!("Failed to encode thumbnail: {e}"))?;

    Ok(format!("data:image/png;base64,{}", encode_base64(&thumb_bytes)))
}

fn parse_screenshot_filename(file_name: &str) -> (String, String) {
    let stem = file_name.strip_suffix(".png").unwrap_or(file_name);
    if let Some((title_part, ts_part)) = stem.rsplit_once('_') {
        if !ts_part.is_empty() && ts_part.chars().all(|c| c.is_ascii_digit()) {
            let readable = title_part.replace('_', " ").trim().to_string();
            return (
                if readable.is_empty() {
                    "Saved Shot".into()
                } else {
                    readable
                },
                ts_part.to_string(),
            );
        }
    }
    (stem.replace('_', " "), "0".into())
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "window".into()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn encode_base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(triple >> 18) & 0x3F] as char);
        out.push(TABLE[(triple >> 12) & 0x3F] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(triple >> 6) & 0x3F] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[triple & 0x3F] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(windows)]
pub fn capture_window_png(
    hwnd_raw: isize,
    window_id: &str,
    window_title: &str,
    screenshots_dir: &Path,
) -> Result<ScreenshotRecord, String> {
    use crate::win32::{get_extended_bounds, is_minimized, is_valid_window, to_hwnd};
    use std::ffi::c_void;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

    if !is_valid_window(hwnd_raw) {
        return Err("Window no longer exists".into());
    }
    if is_minimized(hwnd_raw) {
        return Err("Window is minimized — restore it first before taking a screenshot".into());
    }

    let hwnd = to_hwnd(hwnd_raw);
    let mut win_rect = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut win_rect)
            .map_err(|e| format!("Failed to read window rect: {e}"))?;
    }

    let full_w = (win_rect.right - win_rect.left).max(0);
    let full_h = (win_rect.bottom - win_rect.top).max(0);
    if full_w < 2 || full_h < 2 {
        return Err("Window has zero visible size".into());
    }

    let (ext_left, ext_top, ext_right, ext_bottom) = get_extended_bounds(hwnd_raw)
        .unwrap_or((win_rect.left, win_rect.top, win_rect.right, win_rect.bottom));

    let crop_x = (ext_left - win_rect.left).clamp(0, full_w - 1) as u32;
    let crop_y = (ext_top - win_rect.top).clamp(0, full_h - 1) as u32;
    let crop_w = ((ext_right - ext_left).max(1) as u32).min((full_w as u32) - crop_x);
    let crop_h = ((ext_bottom - ext_top).max(1) as u32).min((full_h as u32) - crop_y);

    let mut rgba_pixels = vec![0u8; (full_w as usize) * (full_h as usize) * 4];

    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err("Failed to acquire screen DC".into());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return Err("Failed to create memory DC".into());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: full_w,
                biHeight: -full_h, // Top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let bitmap = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
            .map_err(|e| {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                format!("CreateDIBSection failed: {e}")
            })?;

        let old_obj = SelectObject(mem_dc, bitmap);
        // PW_RENDERFULLCONTENT = 2 captures hardware-accelerated / DWM content even when occluded
        let ok = PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(2)).as_bool()
            || PrintWindow(hwnd, mem_dc, PRINT_WINDOW_FLAGS(0)).as_bool();

        if ok && !bits_ptr.is_null() {
            let src = std::slice::from_raw_parts(bits_ptr as *const u8, rgba_pixels.len());
            for (dst_px, src_px) in rgba_pixels.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                dst_px[0] = src_px[2]; // R
                dst_px[1] = src_px[1]; // G
                dst_px[2] = src_px[0]; // B
                dst_px[3] = 255;       // Force opaque alpha for GDI/WebView frames
            }
        }

        SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);

        if !ok {
            return Err("PrintWindow failed for target window (it may be protected or elevated)".into());
        }
    }

    let full_img = RgbaImage::from_raw(full_w as u32, full_h as u32, rgba_pixels)
        .ok_or_else(|| "Failed to construct image buffer".to_string())?;
    let cropped = image::imageops::crop_imm(&full_img, crop_x, crop_y, crop_w, crop_h).to_image();

    std::fs::create_dir_all(screenshots_dir)
        .map_err(|e| format!("Failed to create screenshots folder: {e}"))?;

    let epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let safe_name = sanitize_filename(window_title);
    let file_name = format!("{safe_name}_{epoch_ms}.png");
    let file_path = screenshots_dir.join(&file_name);

    cropped
        .save(&file_path)
        .map_err(|e| format!("Failed to save screenshot PNG: {e}"))?;

    let preview_data_url = build_thumbnail_data_url(&cropped)?;

    Ok(ScreenshotRecord {
        id: format!("shot-{epoch_ms}"),
        window_id: window_id.to_string(),
        window_title: window_title.to_string(),
        file_path: file_path.to_string_lossy().to_string(),
        file_name,
        width: crop_w,
        height: crop_h,
        created_at: format!("{epoch_ms}"),
        preview_data_url,
    })
}

#[cfg(not(windows))]
pub fn capture_window_png(
    _hwnd_raw: isize,
    _window_id: &str,
    _window_title: &str,
    _screenshots_dir: &Path,
) -> Result<ScreenshotRecord, String> {
    Err("Per-window capture is currently implemented for Windows".into())
}

pub fn load_saved_screenshots(dir: &Path, max_count: usize) -> Vec<ScreenshotRecord> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let is_png = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("png"))
                .unwrap_or(false);
            if !is_png {
                return None;
            }
            let modified = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            Some((modified, path))
        })
        .collect();

    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(max_count);

    let mut records = Vec::new();
    for (_, path) in files {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(String::from) else {
            continue;
        };
        let Ok(dynamic) = image::open(&path) else {
            continue;
        };
        let rgba = dynamic.to_rgba8();
        let (width, height) = (rgba.width(), rgba.height());
        let Ok(preview_data_url) = build_thumbnail_data_url(&rgba) else {
            continue;
        };
        let (window_title, created_at) = parse_screenshot_filename(&file_name);
        records.push(ScreenshotRecord {
            id: format!("shot-disk-{file_name}"),
            window_id: String::new(),
            window_title,
            file_path: path.to_string_lossy().to_string(),
            file_name,
            width,
            height,
            created_at,
            preview_data_url,
        });
    }
    records
}

pub fn load_image_as_data_url(file_path: &str) -> Result<String, String> {
    let bytes = std::fs::read(file_path).map_err(|e| format!("Failed to read image: {e}"))?;
    Ok(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_window_titles_safely() {
        assert_eq!(sanitize_filename("VS Code: main.rs *"), "VS_Code__main_rs");
        assert_eq!(sanitize_filename("   "), "window");
    }

    #[test]
    fn encodes_base64_rfc4648() {
        assert_eq!(encode_base64(b"float"), "ZmxvYXQ=");
        assert_eq!(encode_base64(b"hi"), "aGk=");
    }

    #[test]
    fn parses_saved_screenshot_filenames() {
        let (title, ts) = parse_screenshot_filename("Windows_Terminal_1760000123456.png");
        assert_eq!(title, "Windows Terminal");
        assert_eq!(ts, "1760000123456");
    }
}
