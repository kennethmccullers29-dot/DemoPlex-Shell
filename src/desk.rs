//! The taskbar of Windows, and the area that maximized windows fill. Neither is a setting that Windows
//! keeps: signing in again or restarting Explorer brings both back.

use std::cell::Cell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

/// Height of the taskbar and width of the sidebar in points, as in the user's design.
pub const BAR: f32 = 22.0;
pub const SIDE: f32 = 107.0;
/// How long a change of the area by Explorer stays before the pieces take it back again.
const CALM: Duration = Duration::from_secs(1);

pub fn scale() -> f32 {
    // SAFETY: a plain call.
    unsafe { GetDpiForSystem() as f32 / 96.0 }
}

/// The main screen in pixels.
pub fn screen() -> RECT {
    // SAFETY: plain calls.
    unsafe { RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) } }
}

/// What the pieces leave to other windows, with or without the sidebar.
pub fn free_area(screen: RECT, scale: f32, side: bool) -> RECT {
    let px = |points: f32| (points * scale).round() as i32;
    RECT { right: screen.right - if side { px(SIDE) } else { 0 }, bottom: screen.bottom - px(BAR), ..screen }
}

fn taskbars() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        // SAFETY: the class names are static, and a window that is gone only ends the search.
        while let Ok(h) = unsafe { FindWindowExW(None, last, class, PCWSTR::null()) } {
            found.push(h);
            last = Some(h);
        }
    }
    found
}

/// The screen without the pieces, as Windows tells all programs.
pub fn area() -> RECT {
    let mut r = RECT::default();
    // SAFETY: the setting is a RECT.
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut r).cast()), Default::default()) };
    r
}

/// Explorer sets its own area again whenever a change is announced, so `take` must not `announce`.
fn set_area(mut to: RECT, announce: bool) {
    let from = area();
    if from == to {
        return;
    }
    let flags = if announce { SPIF_SENDCHANGE } else { Default::default() };
    // SAFETY: the setting is a RECT. Without SPIF_UPDATEINIFILE it isn't saved.
    let _ = unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut to).cast()), flags) };
    // Windows that are maximized already don't follow by themselves.
    let mut change = (from, to);
    // SAFETY: `change` outlives the call, which runs `refit` on this thread.
    let _ = unsafe { EnumWindows(Some(refit), LPARAM(&raw mut change as isize)) };
}

unsafe extern "system" fn refit(h: HWND, change: LPARAM) -> BOOL {
    // SAFETY: `set_area` passes a pair that lives as long as the enumeration.
    unsafe {
        let (from, to) = *(change.0 as *const (RECT, RECT));
        let mut r = RECT::default();
        if IsWindowVisible(h).as_bool()
            && IsZoomed(h).as_bool()
            && MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) == MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY)
            && GetWindowRect(h, &mut r).is_ok()
        {
            let (x, y) = (r.left + to.left - from.left, r.top + to.top - from.top);
            let (right, bottom) = (r.right + to.right - from.right, r.bottom + to.bottom - from.bottom);
            let _ = SetWindowPos(h, None, x, y, right - x, bottom - y, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
    true.into()
}

/// Hides the taskbar and makes room for the pieces. Does nothing if that is already so.
pub fn take(side: bool) {
    for h in taskbars() {
        // SAFETY: plain calls. A stale handle only makes them fail.
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
    // Explorer answers its own announcement by comparing the area with its own. Whoever is faster than that is
    // answered with another one, without end. So its change stays for a moment.
    thread_local!(static LAST: Cell<Option<(RECT, Instant)>> = const { Cell::new(None) });
    let (now, to) = (area(), free_area(screen(), scale(), side));
    if now == to {
        return;
    }
    if let Some((mine, at)) = LAST.get()
        && now != mine
        && at.elapsed() < CALM
    {
        std::thread::spawn(move || {
            std::thread::sleep(CALM.saturating_sub(at.elapsed()));
            crate::piece::wake();
        });
        return;
    }
    set_area(to, false);
    LAST.set(Some((to, Instant::now())));
}

/// Brings back the taskbar and its area. Needs to know nothing about what was before, so it also works
/// after a crash.
pub fn restore() {
    let mut to = screen();
    for h in taskbars() {
        // SAFETY: plain calls. A stale handle only makes them fail.
        let _ = unsafe { ShowWindowAsync(h, SW_SHOWNA) };
    }
    // SAFETY: the structure has its size, and `r` is filled in.
    unsafe {
        let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
        let hides_itself = SHAppBarMessage(ABM_GETSTATE, &mut bar) & ABS_AUTOHIDE as usize != 0;
        let mut r = RECT::default();
        if !hides_itself
            && let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null())
            && GetWindowRect(h, &mut r).is_ok()
            // Windows 11 has it at the bottom only.
            && r.top > to.bottom / 2
        {
            to.bottom = to.bottom.min(r.top);
        }
    }
    set_area(to, true);
}
