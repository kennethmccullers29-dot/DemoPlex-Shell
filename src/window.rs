//! What the ordinary windows of the shell have in common: the frame of the user's design with its shadow, the title
//! with its buttons, and the scrollbar.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use rust_glass::context::HostCommand;
use rust_glass::prelude::*;
use rust_glass::winit::platform::windows::{CornerPreference, WindowExtWindows};
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RDW_INTERNALPAINT, RedrawWindow, ScreenToClient};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::stage::{self, Move, Place, Show, Then};
use crate::{desk, look, piece, shell};

/// The buttons and the scrollbar, cut from the design of the window for the tiles.
pub const PARTS: &[u8] = include_bytes!("../assets/tiles-parts.png");
pub const PARTS_SIZE: Vec2 = vec2(863.0, 777.0);
/// The room around a window for its shadow, at the left and top, and at the right and bottom.
pub const NEAR: f32 = 10.0;
pub const FAR: f32 = 26.0;
pub const LIGHT: Color = Color::hex(0x5D9EEB);
/// How far from its edge a window can be taken to change its size.
const GRIP: f32 = 5.0;

/// Whether the window has more than one size.
fn grows(h: HWND) -> bool {
    // SAFETY: a plain call.
    h.is_invalid() || unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & WS_MAXIMIZEBOX.0 != 0
}

/// Whether the window fills the screen or a part of it, and so has no shadow.
fn full(h: HWND) -> bool {
    // SAFETY: plain calls.
    unsafe { IsZoomed(h).as_bool() || IsWindowArranged(h).as_bool() }
}

/// Where the frame with its shadow goes, and whether the window is maximized.
pub fn place(ctx: &Context, h: isize) -> (Rect, bool) {
    let (s, h) = (ctx.screen, HWND(h as _));
    let outside = !h.is_invalid() && full(h);
    let f = if outside { Rect { min: s.min - vec2(NEAR, NEAR), max: s.max + vec2(FAR, FAR) } } else { s };
    // SAFETY: a plain call.
    (f, outside && unsafe { IsZoomed(h) }.as_bool())
}

/// Whether the window covers the whole screen, without a frame.
static FILLS: AtomicBool = AtomicBool::new(false);

/// Lets the window cover the whole screen, above the taskbar. Returns where it was, with the size it goes back to
/// if it was maximized.
pub fn fill(h: isize) -> (RECT, Option<WINDOWPLACEMENT>) {
    let (h, mut was) = (HWND(h as _), RECT::default());
    let mut zoomed = None;
    // SAFETY: plain calls, with a structure that knows its size.
    unsafe {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetWindowRect(h, &mut was).is_ok() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() {
            FILLS.store(true, Ordering::Relaxed);
            let r = m.rcMonitor;
            if IsZoomed(h).as_bool() {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                zoomed = GetWindowPlacement(h, &mut p).is_ok().then_some(p);
                // Windows doesn't let a maximized window cover the taskbar.
                SetWindowLongW(h, GWL_STYLE, GetWindowLongW(h, GWL_STYLE) & !(WS_MAXIMIZE.0 as i32));
            }
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
        }
    }
    (was, zoomed)
}

pub fn unfill(h: isize, (was, zoomed): (RECT, Option<WINDOWPLACEMENT>)) {
    pointer(true);
    if FILLS.swap(false, Ordering::Relaxed) {
        let h = HWND(h as _);
        // SAFETY: plain calls, and the structure was filled by Windows.
        unsafe {
            let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), was.left, was.top, was.right - was.left, was.bottom - was.top, SWP_FRAMECHANGED);
            if let Some(p) = zoomed {
                let _ = SetWindowPlacement(h, &p);
            }
        }
    }
}

/// On the way into the taskbar and back: asked for, on the way, there, and asked to come back. Or asked for its full
/// size, or its own one again.
static SINKS: AtomicU8 = AtomicU8::new(0);
const ASKED: u8 = 1;
const GOES: u8 = 2;
const DOWN: u8 = 3;
const RETURNS: u8 = 4;
const GROWS: u8 = 5;

/// Whether Windows doesn't show the window, although it is there: until its picture for the way out of the taskbar stands
/// in for it.
static CLOAKED: AtomicBool = AtomicBool::new(false);

pub fn cloak(h: isize, on: bool) {
    CLOAKED.store(on, Ordering::Relaxed);
    let value = windows::core::BOOL::from(on);
    // SAFETY: a plain call for our own window, which reads as much as is given.
    let _ = unsafe { DwmSetWindowAttribute(HWND(h as _), DWMWA_CLOAK, (&raw const value).cast(), 4) };
}

/// Brings a minimized window back that has something to ask.
pub fn ask(h: isize) {
    // SAFETY: plain calls for our own window.
    if h != 0 && unsafe { IsIconic(HWND(h as _)) }.as_bool() {
        let _ = unsafe { ShowWindowAsync(HWND(h as _), SW_RESTORE) };
    }
}

/// Where the button of the window is in the taskbar, which that has left there, or else the middle of the taskbar.
fn button_of(h: HWND) -> Place {
    let s = desk::screen();
    let free = desk::free_area(s, desk::scale(), true);
    // SAFETY: a plain call. What comes back is only a number.
    let at = unsafe { GetPropW(h, piece::BUTTON) }.0 as usize;
    let (left, wide) = if at == 0 { ((s.right / 2 - 80) as f32, 160.0) } else { ((at >> 16) as f32, (at & 0xFFFF) as f32) };
    Place { left, right: left + wide, top: free.bottom as f32, bottom: s.bottom as f32 }
}

/// Called with each frame: starts what the window does when it opens, or changes to or from its full size, or goes
/// into the taskbar and back.
pub fn moves(ctx: &mut Context, h: isize) {
    thread_local!(static OPENED: Cell<bool> = const { Cell::new(false) });
    let (hwnd, mut r) = (HWND(h as _), RECT::default());
    // SAFETY: a plain call that fills in `r`.
    if h == 0 || FILLS.load(Ordering::Relaxed) || unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return;
    }
    if matches!(SINKS.load(Ordering::Relaxed), ASKED | GROWS) {
        // It has to wait for what is still moving.
        ctx.request_repaint();
    }
    let state = SINKS.load(Ordering::Relaxed);
    if CLOAKED.load(Ordering::Relaxed) {
        match state {
            GOES => {}
            // The next frame shows it again. Until then, its picture has taken its place.
            RETURNS => ctx.request_repaint(),
            _ => cloak(h, false),
        }
    }
    let show = match (state, OPENED.replace(true)) {
        (ASKED, _) if ctx.stage.is_none() => {
            SINKS.store(GOES, Ordering::Relaxed);
            Some(Show::new(h, Move::Sink(button_of(hwnd)), Then::Minimize))
        }
        (RETURNS, _) => {
            SINKS.store(0, Ordering::Relaxed);
            ctx.empty = false;
            Some(Show::new(h, Move::Rise(button_of(hwnd)), Then::Stay))
        }
        (GROWS, _) if ctx.stage.is_none() => {
            SINKS.store(0, Ordering::Relaxed);
            // SAFETY: a plain call.
            let to = if unsafe { IsZoomed(hwnd) }.as_bool() { SW_RESTORE } else { SW_MAXIMIZE };
            Some(Show::grow(h, r.into(), to))
        }
        (0, false) => Some(Show::new(h, Move::Open, Then::Stay)),
        _ => None,
    };
    if show.is_some() && !shell::still() {
        ctx.stage = show.map(|s| s as _);
    }
}

/// Closes the window, which swings away. Returns whether it is gone at once.
pub fn close(ctx: &mut Context, h: isize) -> bool {
    // SAFETY: a plain call.
    let hidden = h == 0 || unsafe { IsIconic(HWND(h as _)) }.as_bool();
    // Whoever closes it twice doesn't want to wait.
    if hidden || ctx.stage.is_some() || FILLS.load(Ordering::Relaxed) || shell::still() {
        ctx.host_commands.push(HostCommand::Close);
        return true;
    }
    ctx.stage = Some(Show::new(h, Move::Close, Then::Close));
    ctx.request_repaint();
    false
}

/// Shows or hides the pointer above this window.
pub fn pointer(seen: bool) {
    static HIDDEN: AtomicBool = AtomicBool::new(false);
    if HIDDEN.swap(!seen, Ordering::Relaxed) == seen {
        // SAFETY: a plain call. Windows counts these, so it is called once for each change.
        unsafe { ShowCursor(seen) };
    }
}

/// Lets Windows move the window by its title and size it by its edges, with all that belongs to it, such as snapping
/// and the double click.
unsafe extern "system" fn title_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, sizes: usize) -> LRESULT {
    // SAFETY: Windows calls this with the arguments that belong to the message.
    unsafe {
        let mut r = RECT::default();
        let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        if FILLS.load(Ordering::Relaxed) && matches!(m, WM_NCHITTEST | WM_NCCALCSIZE) {
            return LRESULT(if m == WM_NCHITTEST { HTCLIENT as isize } else { 0 });
        }
        let (kind, down) = (w.0 as u32 & 0xFFF0, IsIconic(h).as_bool());
        let sinks = kind == SC_MINIMIZE;
        let grows = kind == SC_MAXIMIZE && !IsZoomed(h).as_bool() && grows(h) || kind == SC_RESTORE && IsZoomed(h).as_bool();
        if m == WM_SYSCOMMAND && !down && (sinks || grows) && !FILLS.load(Ordering::Relaxed) && !shell::still() {
            if SINKS.load(Ordering::Relaxed) == 0 {
                SINKS.store(if sinks { ASKED } else { GROWS }, Ordering::Relaxed);
                let _ = RedrawWindow(Some(h), None, None, RDW_INTERNALPAINT);
            }
            return LRESULT(0);
        }
        if m == WM_QUERYOPEN && SINKS.load(Ordering::Relaxed) == DOWN && !shell::still() {
            cloak(h.0 as isize, true);
        }
        if m == WM_SIZE {
            if w.0 as u32 == SIZE_MINIMIZED && CLOAKED.load(Ordering::Relaxed) {
                cloak(h.0 as isize, false);
            }
            let (from, to) = if w.0 as u32 == SIZE_MINIMIZED { (GOES, DOWN) } else { (DOWN, RETURNS) };
            let _ = SINKS.compare_exchange(from, to, Ordering::Relaxed, Ordering::Relaxed);
        }
        if m == WM_NCHITTEST && GetClientRect(h, &mut r).is_ok() && ScreenToClient(h, &mut p).as_bool() {
            let px = |v: i32| v as f32 / desk::scale();
            let (near, far) = if full(h) { (0.0, 0.0) } else { (NEAR, FAR) };
            // From here on, zero is the corner of what one sees.
            let (x, y, wide, high) = (px(p.x) - near, px(p.y) - near, px(r.right) - near - far, px(r.bottom) - near - far);
            if sizes != 0 && !IsZoomed(h).as_bool() && x > -GRIP && y > -GRIP && x < wide + GRIP && y < high + GRIP {
                // The dots in the corner are larger than the edge.
                let corner = x > wide - 20.0 && y > high - 20.0;
                let side = if x < GRIP { 0 } else if x > wide - GRIP || corner { 2 } else { 1 };
                let hit = match (if y < GRIP { 0 } else if y > high - GRIP || corner { 2 } else { 1 }, side) {
                    (0, 0) => HTTOPLEFT,
                    (0, 1) => HTTOP,
                    (0, _) => HTTOPRIGHT,
                    (1, 0) => HTLEFT,
                    (1, 2) => HTRIGHT,
                    (2, 0) => HTBOTTOMLEFT,
                    (2, 1) => HTBOTTOM,
                    (2, _) => HTBOTTOMRIGHT,
                    _ => HTCLIENT,
                };
                if hit != HTCLIENT {
                    return LRESULT(hit as isize);
                }
            }
            if (0.0..22.0).contains(&y) && (0.0..wide - 62.0).contains(&x) {
                return LRESULT(HTCAPTION as isize);
            }
            if sizes != 0 {
                return LRESULT(HTCLIENT as isize);
            }
        }
        DefSubclassProc(h, m, w, l)
    }
}

/// Turns the window into one with our frame, in the middle of what the pieces leave free, and no larger. `moved` is
/// how far from the middle, so that several windows don't hide each other.
pub fn dress(window: &Host, size: Vec2, sizes: bool, moved: f32) -> Option<isize> {
    let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else { return None };
    let h = HWND(handle.hwnd.get() as _);
    window.set_decorations(false);
    window.set_resizable(sizes);
    window.set_corner_preference(CornerPreference::DoNotRound);
    window.set_border_color(None);
    let free = desk::free_area(desk::screen(), desk::scale(), true);
    let px = |v: f32| (v * desk::scale()).round() as i32;
    let (w, tall) = (px(size.x).min(free.right - free.left), px(size.y).min(free.bottom - free.top));
    let x = ((free.left + free.right - w) / 2 + px(moved)).clamp(free.left, free.right - w);
    let y = ((free.top + free.bottom - tall) / 2 + px(moved)).clamp(free.top, free.bottom - tall);
    stage::alone(h);
    // SAFETY: the window is alive and belongs to this thread, and `title_proc` keeps no data.
    unsafe {
        let _ = SetWindowSubclass(h, Some(title_proc), 1, sizes as usize);
        let _ = SetWindowPos(h, None, x, y, w, tall, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    Some(h.0 as isize)
}

/// The empty window, of which the edges keep their size: this much at the left, top, right and bottom.
pub fn frame(ui: &mut Ui, image: ImageId, design: Vec2, f: Rect, [left, top, right, bottom]: [f32; 4]) {
    let across = [(0.0, f.min.x), (left, f.min.x + left), (design.x - right, f.max.x - right), (design.x, f.max.x)];
    let down = [(0.0, f.min.y), (top, f.min.y + top), (design.y - bottom, f.max.y - bottom), (design.y, f.max.y)];
    let whole = ui.clip;
    let inside = Rect { min: f.min + vec2(12.0, 12.0), max: f.max - vec2(28.0, 28.0) };
    // Drawn twice, for something shines through where parts meet. The second time they overlap by this much, which the
    // shadow would show.
    for (clip, over) in [(whole, 0.0), (whole.intersect(inside), 1.0)] {
        ui.clip = clip;
        for a in across.windows(2) {
            for d in down.windows(2) {
                let end = |p: &[(f32, f32)]| (p[1].0 + over * (p[1].0 - p[0].0) / (p[1].1 - p[0].1).max(1.0), p[1].1 + over);
                let (x, y) = (end(a), end(d));
                let from = Rect { min: vec2(a[0].0, d[0].0), max: vec2(x.0, y.0) };
                look::part(&mut ui.painter(), image, design, from, Rect { min: vec2(a[0].1, d[0].1), max: vec2(x.1, y.1) });
            }
        }
    }
    ui.clip = whole;
}

/// The title in the middle, with room for an icon before it, and the buttons of the window. Returns where the icon goes.
pub fn title(ui: &mut Ui, parts: ImageId, h: isize, f: Rect, zoomed: bool, text: &str, icon: bool) -> Rect {
    let icon = if icon { 23.0 } else { 0.0 };
    let l = look::fit(ui, text, &TextStyle::new(12.6).weight(Weight::Semibold), f.width() - 260.0);
    let left = ((f.min.x + NEAR + f.max.x - FAR - l.size.x - icon) / 2.0).round();
    let at = vec2(left + icon, (f.min.y + 21.5 - l.size.y / 2.0).round());
    ui.painter().text(at + vec2(1.0, 1.5), &l, Color::hex(0x00287A).alpha(0.45));
    ui.painter().text(at, &l, Color::WHITE);
    let h = HWND(h as _);
    for (label, x, wide) in [("Minimize", 777.0, 16.0), ("Maximize", 794.0, 17.0), ("Close", 811.0, 17.0)] {
        if label == "Maximize" && !grows(h) {
            continue;
        }
        let from = rect(x, 14.0, wide, 15.0);
        let to = vec2(f.max.x - PARTS_SIZE.x + x, f.min.y + 14.0);
        if button(ui, parts, Id::new(label), label, from, to, 0.0).clicked {
            match label {
                // SAFETY: plain calls for our own window. The app may want to ask something before it closes.
                "Close" => _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) },
                // SAFETY: as above.
                "Maximize" => _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(if zoomed { SC_RESTORE } else { SC_MAXIMIZE } as usize), LPARAM(0)) },
                _ => _ = unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) },
            }
        }
    }
    rect(left, f.min.y + 13.0, 16.0, 16.0)
}

/// A button of the design at `to`. `room` is what the picture has around it, for the shadow.
pub fn button(ui: &mut Ui, parts: ImageId, id: Id, label: &str, from: Rect, to: Vec2, room: f32) -> Response {
    let b = Rect::from_min_size(to, from.size());
    let r = look::press(ui, id, label, b);
    look::part(&mut ui.painter(), parts, PARTS_SIZE, from.expand(room), b.expand(room));
    let over = if r.held { Color::black(0.12) } else { Color::white(0.28 * r.hovered as u8 as f32) };
    ui.painter().fill(b, 3.0, over);
    ui.focus_ring(r.id, b, 3.0);
    r
}

/// Scrolls content of this height in `area` by wheel, bar and arrows. The bar goes to `x`, from `track.0` to `track.1`.
#[allow(clippy::too_many_arguments)]
pub fn bar(ui: &mut Ui, parts: ImageId, n: usize, x: f32, area: Rect, track: (f32, f32), height: f32, scroll: &mut f32) {
    let part = |ui: &mut Ui, from: Rect, to: Rect| look::part(&mut ui.painter(), parts, PARTS_SIZE, from, to);
    // The groove and arrows of the right list in the design, and the thumb of the left one.
    let (top, bottom) = (track.0 - 121.0, track.1 - 731.0);
    let long = |y0: f32, y1: f32, to0: f32, to1: f32| {
        (Rect { min: vec2(816.0, y0), max: vec2(838.0, y1) }, Rect { min: vec2(x, to0), max: vec2(x + 22.0, to1) })
    };
    // Without room for its thumb there is only the wheel.
    let fits = track.1 - track.0 > 90.0;
    for (from, to) in [
        long(111.0, 122.0, top + 111.0, top + 122.0),
        long(122.0, 730.0, top + 122.0, bottom + 730.0),
        long(730.0, 741.0, bottom + 730.0, bottom + 741.0),
    ] {
        if fits {
            part(ui, from, to);
        }
    }
    let most = (height - area.height()).max(0.0);
    // The wheel and the arrows say how far to go, and the page gets there softly.
    let id = Id::new(("wheel", n));
    let mut rest = ui.ctx.get::<f32>(id) - ui.scroll_wheel(id, area, false, true).y;
    let mut at = *scroll;
    if most > 0.0 && fits {
        for (label, y, step) in [("Up", top + 111.0, -90.0), ("Down", bottom + 730.0, 90.0)] {
            if look::press(ui, Id::new((label, n)), label, rect(x + 2.0, y, 20.0, 11.0)).clicked {
                rest += step;
            }
        }
        let (from, to) = (top + 124.0, bottom + 728.0);
        let thumb = ((to - from) * area.height() / height).max(70.0);
        let per = (to - from - thumb) / most;
        let b = |at: f32| rect(x + 4.0, from + at.clamp(0.0, most) * per, 16.0, thumb);
        let r = ui.interact(Id::new(("thumb", n)), b(at), Sense::Drag);
        at += r.delta.y / per;
        if r.held {
            rest = 0.0;
        }
        let b = b(at);
        // The ends and the ridges in the middle keep their size.
        let half = (thumb - 24.0) / 2.0 - 10.0;
        let mut y = b.min.y;
        for (from, to, room) in [(169.0, 179.0, 10.0), (180.0, 250.0, half), (256.5, 280.5, 24.0), (290.0, 357.0, half), (358.0, 368.0, 10.0)] {
            part(ui, Rect { min: vec2(550.0, from), max: vec2(566.0, to) }, rect(b.min.x, y, 16.0, room));
            y += room;
        }
        if r.hovered || r.held {
            ui.painter().fill(b.shrink(2.0), 4.0, LIGHT.alpha(0.15));
        }
    }
    let part = if ui.ctx.theme.reduce_motion || rest.abs() < 0.5 { 1.0 } else { 1.0 - (-ui.ctx.dt / 0.05).exp() };
    let to = at + rest * part;
    let at = to.clamp(0.0, most);
    rest = if at == to { rest * (1.0 - part) } else { 0.0 };
    ui.ctx.set(id, rest);
    if at != *scroll || rest != 0.0 {
        *scroll = at;
        ui.ctx.request_repaint();
    }
}
