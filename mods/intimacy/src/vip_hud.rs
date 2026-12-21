use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetForegroundWindow, GetWindowThreadProcessId,
};

// Larp centers the 16:9 picture inside the resizable client, including black bars.
fn hud_region(
    client_w: i32, client_h: i32, right: i32, y: i32, width: usize, height: usize,
) -> Option<(i32, i32, i32, i32)> {
    let w = client_w.min((client_h * 16 + 4) / 9);
    let h = client_h.min((client_w * 9 + 8) / 16);
    if h < 1440 / 4 {
        return None; // Less than one source pixel per 4x4 label cell.
    }
    let scale = |p: i32| (p * h + 720) / 1440;
    let x = (client_w - w) / 2 + w - scale(right);
    let top = (client_h - h) / 2 + if y < 0 { h - scale(-y) } else { scale(y) };
    Some((x, top, scale(width as i32), scale(height as i32)))
}

// Coordinates are offsets from the right and top (negative y from bottom) at 1440p.
pub(super) fn sample<T>(
    right: i32,
    y: i32,
    width: usize,
    height: usize,
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        let mut rect = RECT::default();
        let mut origin = POINT::default();
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() || GetClientRect(hwnd, &mut rect) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return None;
        }
        let (left, top, src_w, src_h) = hud_region(rect.right, rect.bottom, right, y, width, height)?;
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return None;
        }
        let dc = CreateCompatibleDC(screen);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut result = None;
        if !dc.is_null() && !bitmap.is_null() && !bits.is_null() {
            let old = SelectObject(dc, bitmap);
            SetStretchBltMode(dc, COLORONCOLOR);
            if !old.is_null() && GetForegroundWindow() == hwnd && StretchBlt(
                dc, 0, 0, width as i32, height as i32, screen,
                origin.x + left, origin.y + top, src_w, src_h, SRCCOPY,
            ) != 0 && GdiFlush() != 0 {
                result = read(std::slice::from_raw_parts(bits.cast(), width * height * 4));
            }
            SelectObject(dc, old);
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        ReleaseDC(null_mut(), screen);
        result
    }
}

#[test]
fn hud_uses_the_picture_edges_after_window_resizes() {
    let region = |w, h| hud_region(w, h, 304, -312, 208, 192);
    assert_eq!(region(1278, 665), Some((1090, 521, 96, 89)));
    assert_eq!(region(1280, 720), Some((1128, 564, 104, 96)));
    assert_eq!(region(1280, 800), Some((1128, 604, 104, 96)));
    assert_eq!(region(2560, 1440), Some((2256, 1128, 208, 192)));
    assert_eq!(region(120, 0), None);
    assert_eq!(hud_region(1280, 800, 192, 36, 152, 48), Some((1184, 58, 76, 24)));
}
