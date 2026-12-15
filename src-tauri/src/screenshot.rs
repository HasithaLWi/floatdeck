use crate::models::ScreenshotRecord;
use std::path::Path;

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
    use image::codecs::png::PngEncoder;
    use image::{ColorType, ImageEncoder, RgbaImage};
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

    // Build compact thumbnail preview for instant UI display
    let max_preview_w = 420u32;
    let thumb = if crop_w > max_preview_w {
        let ratio = max_preview_w as f32 / crop_w as f32;
        let thumb_h = ((crop_h as f32) * ratio).round().max(1.0) as u32;
        image::imageops::resize(
            &cropped,
            max_preview_w,
            thumb_h,
            image::imageops::FilterType::Triangle,
        )
    } else {
        cropped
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

    let preview_data_url = format!("data:image/png;base64,{}", encode_base64(&thumb_bytes));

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
}
