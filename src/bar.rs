//! The taskbar: Start, a button for each window, and the clock.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rust_glass::prelude::*;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::piece::{self, Message};
use crate::windows_list::{self as list, Win};
use crate::{desk, look, preview, shell};

/// The size of the design that `assets/bar-parts.png` was cut from.
const DESIGN: Vec2 = vec2(1920.0, desk::BAR);
/// `assets/start-button.png`, from the user's designs: the button at rest, under the mouse, and while Start is open.
const START: Vec2 = vec2(70.0, 3.0 * desk::BAR);
/// What the window buttons leave free for Start, and for the clock and the round button.
const LEFT: f32 = 80.0;
const RIGHT: f32 = 90.0;
/// Seconds for which the button of a new window flashes.
const FLASH: f64 = 0.55;
/// How long the mouse rests on a button until the preview comes.
const REST: f64 = 0.4;

/// Where the button of each window goes: in the middle of the screen, groups close together, and narrower when there are many.
pub fn buttons(groups: &[usize], screen: f32) -> Vec<Vec<(f32, f32)>> {
    let count: usize = groups.iter().sum();
    if count == 0 {
        return Vec::new();
    }
    let room = screen - LEFT - RIGHT;
    let gaps = groups.len() as f32 - 1.0;
    let gap = 2.0;
    let width = ((room - gaps * gap) / count as f32).min(161.0);
    let all = width * count as f32 + gaps * gap;
    let mut x = ((screen - all) / 2.0).clamp(LEFT, (screen - RIGHT - all).max(LEFT)).round();
    let mut place = |n: &usize| {
        let group = (0..*n).map(|i| (x + i as f32 * width, width)).collect();
        x += *n as f32 * width + gap;
        group
    };
    groups.iter().map(&mut place).collect()
}

#[derive(Default)]
pub struct Bar {
    pub windows: Vec<Win>,
    pub front: isize,
    pub icons: HashMap<isize, Option<ImageId>>,
    pub full_screen: bool,
    /// The user closed the sidebar.
    pub no_side: bool,
    art: Option<(ImageId, ImageId)>,
    pub start_open: bool,
    pub hwnd: isize,
    /// Until when the sidebar may be on its way out.
    side_goes: Option<Instant>,
    /// When each window got its button. The first ones were there before.
    since: HashMap<isize, Option<f64>>,
    own: String,
    still: bool,
    /// The button under the mouse, since when, and whether nothing more is to be done about it.
    hover: Option<(isize, f64, bool)>,
}

pub fn run() -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    rust_glass::run(piece::options(piece::BAR), Bar::default())
}

fn place() -> RECT {
    let (s, free) = (desk::screen(), desk::free_area(desk::screen(), desk::scale(), true));
    RECT { top: free.bottom, ..s }
}

/// Called for events of all windows. Only tells that something may have changed.
unsafe extern "system" fn changed(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
    // SAFETY: a plain call.
    let part = unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32 & WS_CHILD.0 != 0;
    if object == OBJID_WINDOW.0 && child == 0 && !part {
        piece::wake();
    }
}

pub fn clock() -> (String, Duration) {
    // SAFETY: plain calls. The text ends with a zero that isn't part of it.
    unsafe {
        let now = GetLocalTime();
        let mut text = [0u16; 32];
        let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, Some(&now), PCWSTR::null(), Some(&mut text));
        let left = 60_000 - (now.wSecond as u64 * 1000 + now.wMilliseconds as u64).min(59_999);
        (String::from_utf16_lossy(&text[..(n - 1).max(0) as usize]).to_lowercase(), Duration::from_millis(left + 20))
    }
}

/// Windows doesn't let a window in the background come back to the front, but it does let it show again.
fn show(h: Option<HWND>, on: bool) {
    if let Some(h) = h {
        // SAFETY: a plain call. A stale handle only makes it fail.
        let _ = unsafe { ShowWindowAsync(h, if on { SW_SHOWNA } else { SW_HIDE }) };
    }
}

impl Bar {
    pub fn load_art(&mut self, ctx: &mut Context) {
        self.art = look::art(ctx, [include_bytes!("../assets/bar-parts.png"), include_bytes!("../assets/start-button.png")]).map(|[a, b]| (a, b));
    }

    fn toggle_side(&mut self) {
        self.no_side = !self.no_side;
        desk::take(!self.no_side);
        if self.no_side {
            self.side_goes = Some(Instant::now() + Duration::from_secs(1));
            piece::send(piece::SIDE, Message::HideSide);
        } else {
            piece::send(piece::SIDE, Message::ShowSide);
            show(piece::find(piece::SIDE), true);
        }
    }

    /// Shows the previews of the group whose button the mouse rests on. From one to the next it goes at once.
    fn watch(&mut self, ctx: &mut Context, over: Option<(isize, Vec<isize>, Rect)>, pressed: bool) {
        let Some((w, group, b)) = over.filter(|_| self.hwnd != 0) else {
            self.hover = None;
            return;
        };
        let h = self.hover.get_or_insert((w, ctx.time, false));
        if h.0 != w {
            *h = (w, ctx.time, false);
        }
        if pressed {
            h.2 = true;
            piece::send(piece::PREVIEW, Message::HidePreview);
        }
        if h.2 {
            return;
        }
        // SAFETY: a plain call.
        let there = || piece::find(piece::PREVIEW).is_some_and(|p| unsafe { IsWindowVisible(p) }.as_bool());
        let left = h.1 + REST - ctx.time;
        if left <= 0.0 || there() {
            h.2 = true;
            let px = |v: f32| (v * ctx.pixels_per_point).round() as u32;
            for (n, w) in group.iter().enumerate() {
                piece::send_with(piece::PREVIEW, Message::InPreview, preview::pack(*w, n as u32, 0));
            }
            piece::send_with(piece::PREVIEW, Message::ShowPreview, preview::pack(w, px(b.min.x), px(b.width())));
        } else {
            ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
    }

    /// Reads the windows again. Returns whether the taskbar looks different now.
    fn refresh(&mut self, ctx: &mut Context) -> bool {
        desk::take(!self.no_side);
        let front = list::front();
        let full = list::is_full_screen(front);
        if full != self.full_screen {
            self.full_screen = full;
            show(Some(list::hwnd(self.hwnd)), !full);
            show(piece::find(piece::SIDE), !full && !self.no_side);
        }
        // Also after it crashed and started again.
        if self.no_side
            && self.side_goes.is_none_or(|t| t < Instant::now())
            && let Some(h) = piece::find(piece::SIDE)
            // SAFETY: a plain call.
            && unsafe { IsWindowVisible(h) }.as_bool()
        {
            show(Some(h), false);
        }
        let mut windows = list::merge(&self.windows, list::list());
        list::name_programs(&mut windows);
        // SAFETY: a plain call.
        let start = piece::find(piece::START).is_some_and(|h| unsafe { IsWindowVisible(h) }.as_bool());
        let same = windows == self.windows && front == self.front && start == self.start_open;
        self.start_open = start;
        (self.windows, self.front) = (windows, front);
        for w in &self.windows {
            self.icons.entry(w.handle).or_insert_with(|| list::icon(w.handle).map(|p| p.upload(ctx)));
        }
        self.since.retain(|h, _| self.windows.iter().any(|w| w.handle == *h));
        self.icons.retain(|h, image| {
            let stays = self.windows.iter().any(|w| w.handle == *h);
            if !stays && let Some(i) = image {
                ctx.remove_image(*i);
            }
            stays
        });
        !same
    }
}

impl App for Bar {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        let Some(h) = piece::dress(ctx, window, place(), true) else { return };
        piece::follow_wallpaper(h.0 as isize);
        self.hwnd = h.0 as isize;
        let kinds = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        for (first, last) in kinds {
            // SAFETY: `changed` is a plain function, and the hooks stay until the process ends.
            unsafe { SetWinEventHook(first, last, None, Some(changed), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) };
        }
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.load_art(ctx);
        self.own = std::env::current_exe().map_or(String::new(), |p| p.to_string_lossy().into_owned());
        self.still = shell::still();
        self.refresh(ctx);
        self.since = self.windows.iter().map(|w| (w.handle, Some(f64::MIN))).collect();
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        piece::place_if_moved(self.hwnd, place());
        let toggled = piece::received(Message::ToggleSide);
        if toggled {
            self.toggle_side();
        }
        self.refresh(ctx) || toggled
    }

    fn window_event(&mut self, _: &mut Context, event: &WindowEvent) -> bool {
        // Alt+F4 and such are for real windows.
        matches!(event, WindowEvent::CloseRequested)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let screen = ctx.screen;
        let (time, next) = clock();
        ctx.request_repaint_after(next);
        region(ctx, "bar", screen, |ui| {
            let blue = Color::hex(0x3F7ECC);
            ui.painter().fill(Rect { max: vec2(screen.max.x, 1.0), ..screen }, 0.0, Color::hex(0x81BBFF).alpha(0.7));
            ui.painter().gradient(Rect { min: vec2(0.0, 1.0), ..screen }, 0.0, blue.alpha(0.8 * look::GLASS), blue.alpha(0.6 * look::GLASS), vec2(0.0, 1.0));
            let art = self.art;
            let part = |ui: &mut Ui, from: Rect, to: Rect| {
                if let Some((art, _)) = art {
                    look::part(&mut ui.painter(), art, DESIGN, from, to);
                }
            };
            let height = screen.height();
            let middle = 9.5;

            let start = rect(0.0, 0.0, 72.0, height);
            let r = look::press(ui, Id::new("start"), "Start", start);
            let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
            let open = ui.ctx.animate(r.id.with("open"), self.start_open as u8 as f32, Tuning::SNAP);
            if let Some((_, art)) = art {
                // What is below goes last, so that the button never looks thin on the way.
                let over = level.max(open);
                for (n, alpha) in [(0.0, 1.0 - over * over), (1.0, level * (1.0 - open * open)), (2.0, open)] {
                    let from = Rect { min: vec2(0.0, n / 3.0), max: vec2(1.0, (n + 1.0) / 3.0) };
                    ui.painter().image(rect(0.0, 0.0, START.x, START.y / 3.0), 0.0, art, from, Color::white(alpha.clamp(0.0, 1.0)));
                }
            }
            ui.focus_ring(r.id, start.shrink(1.0), 2.0);
            if r.clicked {
                piece::send(piece::START, Message::ToggleStart);
            }

            let groups = list::groups(&self.windows);
            let (mut over, mut menu, mut pressed) = (None, None, r.clicked);
            let counts: Vec<usize> = groups.iter().map(Vec::len).collect();
            for (group, places) in groups.iter().zip(buttons(&counts, screen.width())) {
                let handles = || group.iter().map(|i| self.windows[*i].handle).collect::<Vec<_>>();
                let all = rect(places[0].0, 0.0, places[0].1 * places.len() as f32, height);
                for (n, (i, (x, width))) in group.iter().zip(places).enumerate() {
                    let w = &self.windows[*i];
                    let b = rect(x, 0.0, width, height);
                    // The design has one button alone, and a group of three.
                    let from = match (n == 0, n + 1 == group.len()) {
                        (true, true) => 623.0..783.0,
                        (true, false) => 806.0..966.0,
                        (false, false) => 966.0..1127.0,
                        (false, true) => 1127.0..1288.0,
                    };
                    part(ui, Rect { min: vec2(from.start, 0.0), max: vec2(from.end, height) }, b);
                    let is_front = w.handle == self.front;
                    let r = look::press(ui, Id::new(("window", w.handle)), &w.title, b);
                    let level = if r.held { 0.4 } else { 0.18 * r.hovered as u8 as f32 + 0.22 * is_front as u8 as f32 };
                    let level = ui.ctx.animate(r.id.with("level"), level, Tuning::SNAP);
                    ui.painter().fill(Rect { min: b.min + vec2(1.0, 1.0), max: b.max - vec2(1.0, 1.0) }, 0.0, Color::white(level));
                    ui.focus_ring(r.id, b.shrink(1.0), 2.0);
                    // The button of a new window flashes.
                    let time = ui.ctx.time;
                    let since = *self.since.entry(w.handle).or_default().get_or_insert(time);
                    let left = 1.0 - ((time - since) / FLASH).clamp(0.0, 1.0) as f32;
                    if left > 0.0 && !self.still {
                        let mut p = ui.painter();
                        p.fill(b, 0.0, Color::white(0.35 * left * left));
                        let light = Rect::from_center_size(b.center(), vec2(width * (0.9 - 0.5 * left), 4.0));
                        p.shadow(light, 2.0, 9.0, Color::white(left));
                        ui.ctx.request_repaint();
                    }
                    if w.program.eq_ignore_ascii_case(&self.own) {
                        let px = |v: f32| (v * ui.ctx.pixels_per_point).round().max(1.0) as usize;
                        // SAFETY: a plain call for a window of ours. A stale handle only makes it fail.
                        let _ = unsafe { SetPropW(list::hwnd(w.handle), piece::BUTTON, Some(HANDLE((px(b.min.x) << 16 | px(width)) as _))) };
                    }

                    // Icon and title in the middle, as far as they fit.
                    let icon = self.icons.get(&w.handle).copied().flatten();
                    let before = if icon.is_some() { 21.0 } else { 0.0 };
                    let title = ui.layout_text(&w.title, &TextStyle::new(11.0)).size.x;
                    let room = (width - 14.0 - before).max(0.0);
                    let x = (b.center().x - (before + title.min(room)) / 2.0).max(b.min.x + 3.0).round();
                    if let Some(image) = icon {
                        ui.painter().image(rect(x, 2.0, 16.0, 16.0).intersect(b), 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                    }
                    if room > 16.0 {
                        look::faded(ui, &w.title, TextStyle::new(11.0), Color::WHITE, x + before, middle + 0.5, room, &look::ON_BAR);
                    }
                    if r.hovered {
                        over = Some((w.handle, handles(), all));
                    }
                    if r.clicked {
                        list::switch(w.handle, is_front);
                    }
                    if r.secondary_clicked {
                        menu = Some((w.handle, handles()));
                    }
                    pressed |= r.clicked || r.secondary_clicked;
                }
            }

            self.watch(ui.ctx, over, pressed);
            if let Some((w, group)) = menu.filter(|_| self.hwnd != 0) {
                list::ask(self.hwnd, w, &group);
                ui.ctx.request_repaint();
            }

            let l = ui.layout_text(&time, &TextStyle::new(11.0));
            look::shaded(&mut ui.painter(), &l, vec2(screen.max.x - 30.0 - l.size.x, (12.0 - l.size.y * 0.5).round()), Color::hex(0xDCEEFF), &look::ON_BAR);

            // Hides the sidebar, or brings it back.
            let b = rect(screen.max.x - 22.0, 1.0, 22.0, height - 1.0);
            let r = look::press(ui, Id::new("side"), if self.no_side { "Show the sidebar" } else { "Hide the sidebar" }, b);
            let mut from = rect(DESIGN.x - 27.0, 0.0, 27.0, height);
            if self.no_side {
                // Upside down, around the middle of the button.
                (from.min.y, from.max.y) = (23.0, 1.0);
            }
            part(ui, from, rect(screen.max.x - 27.0, 0.0, 27.0, height));
            let round = Rect::from_center_size(vec2(screen.max.x - 12.5, 11.5), vec2(13.0, 13.0));
            ui.painter().fill(round, Corner::Capsule, Color::white(0.35 * r.hovered as u8 as f32));
            if r.clicked {
                self.toggle_side();
            }
        });
    }
}
