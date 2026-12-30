//! The live pictures of the windows of a group over its buttons in the taskbar, each with a cross to close it. Windows draws
//! the pictures itself. The taskbar only says when to show them. This piece looks where the mouse is, and goes when that has
//! left both.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rust_glass::prelude::*;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::PtInRect;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::piece::{self, Message};
use crate::windows_list::{self as list, hwnd};
use crate::{desk, look, menus, shell};

pub const SIZE: Vec2 = vec2(222.0, 160.0);
/// How wide each one is, for `count` of them on a screen that is `screen` wide.
pub fn width(count: usize, screen: f32) -> f32 {
    (screen / count.max(1) as f32).floor().min(SIZE.x)
}

/// Where the picture goes in number `n`, which keeps its shape in it.
fn room(n: usize, width: f32) -> Rect {
    rect(n as f32 * width + 8.0, 27.0, (width - 16.0).max(1.0), 125.0)
}

/// Between the taskbar and the preview.
const GAP: f32 = 4.0;
/// How long it stays after the mouse left, so that it can go from the button to the preview.
const STAY: Duration = Duration::from_millis(250);
const COME: f64 = 0.14;

/// A window and the buttons of its group, in pixels, as one number for a message. Windows only uses 32 bits of a handle.
pub fn pack(handle: isize, left: u32, width: u32) -> isize {
    (handle as u32 as u64 | (left as u64 & 0xFFFF) << 32 | (width as u64 & 0xFFFF) << 48) as isize
}

pub fn unpack(n: isize) -> (isize, i32, i32) {
    let n = n as u64;
    (n as u32 as i32 as isize, (n >> 32 & 0xFFFF) as i32, (n >> 48) as i32)
}

/// The largest place in the middle of `room` with the shape of `size`, but never larger than the window itself.
pub fn fit(size: (i32, i32), room: RECT) -> RECT {
    let (w, h) = ((room.right - room.left) as f32, (room.bottom - room.top) as f32);
    let scale = (w / size.0.max(1) as f32).min(h / size.1.max(1) as f32).min(1.0);
    let (tw, th) = ((size.0 as f32 * scale).round() as i32, (size.1 as f32 * scale).round() as i32);
    let (x, y) = ((room.left + room.right - tw) / 2, (room.top + room.bottom - th) / 2);
    RECT { left: x, top: y, right: x + tw, bottom: y + th }
}

/// One window of the group.
#[derive(Default)]
pub struct Card {
    pub of: isize,
    pub title: String,
    pub icon: Option<ImageId>,
    /// What Windows calls the picture.
    pub thumb: isize,
}

#[derive(Default)]
pub struct Preview {
    hwnd: isize,
    paper: Option<ImageId>,
    /// The windows that are shown.
    pub cards: Vec<Card>,
    /// The one whose button the mouse is on, or was on last.
    pub at: isize,
    /// The place of the buttons on the screen.
    buttons: RECT,
    /// When it began to come. Without a number, that is the next frame.
    since: f64,
    leaves: Option<Instant>,
}

pub fn run() -> Result<(), String> {
    rust_glass::run(Options { visible: false, ..piece::options(piece::PREVIEW) }, Preview::default())
}

fn px(v: f32) -> i32 {
    (v * desk::scale()).round() as i32
}

fn drop_card(ctx: &mut Context, c: Card) {
    if c.thumb != 0 {
        // SAFETY: a plain call for a picture of ours. It fails if the window is gone already.
        let _ = unsafe { DwmUnregisterThumbnail(c.thumb) };
    }
    if let Some(i) = c.icon {
        ctx.remove_image(i);
    }
}

impl Preview {
    fn width(&self) -> f32 {
        let s = desk::screen();
        width(self.cards.len(), (s.right - s.left) as f32 / desk::scale())
    }

    fn show(&mut self, ctx: &mut Context, group: Vec<isize>, (at, left, width): (isize, i32, i32)) {
        let was = !self.cards.is_empty();
        let s = desk::screen();
        self.buttons = RECT { left: s.left + left, right: s.left + left + width, top: s.bottom - px(desk::BAR), bottom: s.bottom };
        (self.at, self.leaves) = (at, None);
        // Within a group, the pictures stay.
        if !self.cards.iter().map(|c| c.of).eq(group.iter().copied()) {
            self.cards.drain(..).for_each(|c| drop_card(ctx, c));
            // SAFETY: a plain call. Without a picture, the title is still shown.
            let thumb = |of| unsafe { DwmRegisterThumbnail(hwnd(self.hwnd), hwnd(of)) }.unwrap_or(0);
            let card = |of| Card { of, title: list::title(hwnd(of)), icon: list::icon(of).map(|p| p.upload(ctx)), thumb: thumb(of) };
            self.cards = group.into_iter().map(card).collect();
        }
        if !was {
            self.since = f64::NAN;
        }
        self.arrange(if was || shell::still() { 1.0 } else { 0.0 });
        // SAFETY: a plain call for our own window.
        let _ = unsafe { ShowWindow(hwnd(self.hwnd), SW_SHOWNA) };
        ctx.empty = false;
        ctx.request_repaint();
    }

    fn hide(&mut self, ctx: &mut Context) {
        self.cards.drain(..).for_each(|c| drop_card(ctx, c));
        self.leaves = None;
        ctx.empty = true;
        // SAFETY: as above.
        let _ = unsafe { ShowWindow(hwnd(self.hwnd), SW_HIDE) };
    }

    /// Where the window goes and what is seen of the pictures, as far as it has come. It rises a little.
    fn arrange(&self, t: f32) {
        let wide = self.width();
        let (s, w, h) = (desk::screen(), px(wide * self.cards.len() as f32), px(SIZE.y));
        let x = ((self.buttons.left + self.buttons.right - w) / 2).clamp(s.left, (s.right - w).max(s.left));
        let y = self.buttons.top - px(GAP) - h + px(10.0 * (1.0 - t).powi(2));
        piece::place_if_moved(self.hwnd, RECT { left: x, top: y, right: x + w, bottom: y + h });
        for (n, c) in self.cards.iter().enumerate().filter(|(_, c)| c.thumb != 0) {
            // SAFETY: plain calls for a picture of ours, with a structure that lives until they return.
            unsafe {
                let size = DwmQueryThumbnailSourceSize(c.thumb).unwrap_or_default();
                let r = room(n, wide);
                let r = RECT { left: px(r.min.x), top: px(r.min.y), right: px(r.max.x), bottom: px(r.max.y) };
                let how = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
                    rcDestination: fit((size.cx, size.cy), r),
                    opacity: (t * 255.0) as u8,
                    fVisible: true.into(),
                    ..Default::default()
                };
                let _ = DwmUpdateThumbnailProperties(c.thumb, &how);
            }
        }
    }

    /// Whether the mouse is on the buttons, on the previews, or between them.
    fn has_mouse(&self) -> bool {
        let (mut p, mut r) = (POINT::default(), RECT::default());
        // SAFETY: plain calls that fill in what they get.
        unsafe {
            let _ = GetCursorPos(&mut p);
            let _ = GetWindowRect(hwnd(self.hwnd), &mut r);
            r.bottom = self.buttons.top;
            PtInRect(&r, p).as_bool() || PtInRect(&self.buttons, p).as_bool()
        }
    }
}

impl App for Preview {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        let at = RECT { left: 0, top: 0, right: px(SIZE.x), bottom: px(SIZE.y) };
        self.hwnd = piece::dress(ctx, window, at, true).map_or(0, |h| h.0 as isize);
        ctx.empty = true;
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.paper = Some(menus::paper().upload(ctx));
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        if piece::received(Message::ShowPreview) {
            let group = piece::GROUP.lock().unwrap().clone();
            self.show(ctx, group, unpack(piece::GIVEN.load(Ordering::Relaxed)));
        }
        if piece::received(Message::HidePreview) && !self.cards.is_empty() {
            self.hide(ctx);
        }
        !self.cards.is_empty()
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if self.hwnd != 0 && !self.cards.is_empty() {
            // SAFETY: a plain call.
            let gone = |c: &mut Card| !unsafe { IsWindowVisible(hwnd(c.of)) }.as_bool();
            self.cards.extract_if(.., gone).for_each(|c| drop_card(ctx, c));
            if self.has_mouse() {
                self.leaves = None;
            }
            let until = *self.leaves.get_or_insert_with(|| Instant::now() + STAY);
            if self.cards.is_empty() || until <= Instant::now() {
                return self.hide(ctx);
            }
            if self.since.is_nan() {
                self.since = ctx.time;
            }
            let t = if shell::still() { 1.0 } else { ((ctx.time - self.since) / COME).clamp(0.0, 1.0) as f32 };
            self.arrange(t);
            if t < 1.0 {
                ctx.request_repaint();
            }
            ctx.request_repaint_after(Duration::from_millis(80));
            for c in &mut self.cards {
                let title = list::title(hwnd(c.of));
                if !title.is_empty() {
                    c.title = title;
                }
            }
        }
        let wide = self.width();
        let all = rect(0.0, 0.0, wide * self.cards.len() as f32, SIZE.y);
        let mut done = false;
        region(ctx, "preview", all, |ui| {
            if let Some(paper) = self.paper {
                ui.painter().image(all, 0.0, paper, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            ui.painter().stroke(all.shrink(0.5), 0.0, 1.0, Color::white(0.35));
            for (n, card) in self.cards.iter().enumerate() {
                let b = rect(n as f32 * wide, 0.0, wide, SIZE.y);
                let whole = look::press(ui, Id::new(("open", card.of)), &card.title, b);
                let c = rect(b.max.x - 25.0, 5.0, 18.0, 18.0);
                let r = look::press(ui, Id::new(("close", card.of)), &format!("Close {}", card.title), c);
                if self.cards.len() > 1 && (whole.hovered || r.hovered || card.of == self.at) {
                    look::glow(&mut ui.painter(), b.shrink(3.0), 1.0);
                }
                ui.painter().fill(b, 0.0, Color::white(0.1 * whole.hovered as u8 as f32));
                ui.painter().fill(room(n, wide), 0.0, Color::hex(0x0B2A5C).alpha(0.25));
                let mut x = b.min.x + 9.0;
                if let Some(i) = card.icon {
                    ui.painter().image(rect(x, 6.0, 16.0, 16.0), 0.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                    x += 21.0;
                }
                let left = c.min.x - 5.0 - x;
                if left > 8.0 {
                    look::faded(ui, &card.title, TextStyle::new(11.0), Color::WHITE, x, 14.0, left, &look::ON_MENU);
                }
                let mut p = ui.painter();
                if r.hovered {
                    p.gradient(c, 3.0, Color::hex(0xF08A6C), Color::hex(0xD0442A), vec2(0.0, 1.0));
                    p.stroke(c.shrink(0.5), 2.5, 1.0, Color::white(0.5));
                }
                for way in [1.0, -1.0] {
                    let o = vec2(3.5, 3.5 * way);
                    p.line(c.center() - o, c.center() + o, 1.6, Color::WHITE);
                }
                drop(p);
                if r.clicked {
                    list::close(card.of);
                    // The others of a group stay.
                    done = self.cards.len() == 1;
                } else if whole.clicked {
                    list::switch(card.of, false);
                    done = true;
                }
            }
        });
        if done {
            self.hide(ctx);
        }
    }
}
