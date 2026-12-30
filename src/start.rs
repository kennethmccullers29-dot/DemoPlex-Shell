//! Start, after the user's design in Figma: `assets/start-background.png` is its empty frame, and
//! `assets/start-parts.png` has its icons at the places where they belong. Both are twice as large as on
//! the screen. The positions below are those of the design.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{scroll_offset, set_scroll_offset};
use rust_glass::widgets::text_edit::TextEdit;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::Shell::SIIGBF_THUMBNAILONLY;

use crate::apps::{self, Found};
use crate::piece::{self, Message};
use crate::pins::{self, Line, Pins};
use crate::stage::{self, Move, Show, Then};
use crate::{desk, files, fresh, look, picture, shell};

const SIZE: Vec2 = vec2(362.0, 457.0);
/// Without the shadow at the top and at the right.
const FRAME: Rect = Rect { min: vec2(0.0, 13.0), max: vec2(319.0, 457.0) };
const ROW: f32 = 30.0;
/// Below the lines, the rows are closer together.
const LOW: f32 = 27.0;
/// So many programs are large.
const LARGE: usize = 3;
const TEXT: f32 = 12.0;
/// Where the arrow is in the design, next to "All Programs".
const ARROW: Rect = Rect { min: vec2(124.0, 406.0), max: vec2(150.0, 438.0) };

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Lock,
    LogOff,
    Sleep,
    Restart,
    ShutDown,
    Exit,
}

const SHUT_DOWN: &[(&str, Power)] =
    &[("Shut down", Power::ShutDown), ("Restart", Power::Restart), ("Sleep", Power::Sleep), ("Exit LongDays", Power::Exit)];
const LOG_OFF: &[(&str, Power)] = &[("Log off", Power::LogOff), ("Lock", Power::Lock)];

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Page {
    #[default]
    Main,
    Programs,
    /// The ten programs used most.
    Top,
    Drives,
    ShutDown,
    LogOff,
}

pub struct Start {
    pub page: Page,
    pub apps: Vec<apps::App>,
    used: Vec<usize>,
    /// The ids of the newly installed ones.
    pub fresh: Vec<String>,
    drives: Vec<apps::App>,
    pub pins: Pins,
    /// Each icon, and the same one turned.
    icons: HashMap<String, (ImageId, ImageId)>,
    /// The frame and the parts of the design.
    art: Option<(ImageId, ImageId)>,
    /// The picture of the user's account.
    me: Option<ImageId>,
    /// What is behind Start, blurred.
    pub behind: Option<ImageId>,
    found: (Sender<Found>, Receiver<Found>),
    pub text: String,
    pub chosen: usize,
    field: Option<Id>,
    open: bool,
    hwnd: isize,
    /// Scroll to the chosen program.
    follow: bool,
    name: String,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            page: Page::Main,
            apps: Vec::new(),
            used: Vec::new(),
            fresh: Vec::new(),
            drives: Vec::new(),
            pins: Pins::default(),
            icons: HashMap::new(),
            art: None,
            me: None,
            behind: None,
            found: channel(),
            text: String::new(),
            chosen: 0,
            field: None,
            open: false,
            hwnd: 0,
            follow: false,
            name: crate::live::user_name(),
        }
    }
}

pub fn run() -> Result<(), String> {
    rust_glass::run(Options { visible: false, ..piece::options(piece::START) }, Start::default())
}

fn place() -> RECT {
    let (s, scale) = (desk::free_area(desk::screen(), desk::scale(), true), desk::scale());
    let px = |v: f32| (v * scale).round() as i32;
    RECT { left: 0, right: px(SIZE.x), top: (s.bottom - px(SIZE.y)).max(0), bottom: s.bottom }
}

/// Ends the work at this computer, or the shell.
pub fn end(what: Power) {
    let shutdown = |how: &[&str]| {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Err(e) = std::process::Command::new("shutdown").args(how).creation_flags(CREATE_NO_WINDOW).spawn() {
            eprintln!("can't shut down: {e}");
        }
    };
    // SAFETY: plain calls.
    unsafe {
        match what {
            Power::Lock => _ = LockWorkStation(),
            Power::Sleep => _ = SetSuspendState(false, false, false),
            Power::LogOff => shutdown(&["/l"]),
            Power::Restart => shutdown(&["/r", "/t", "0"]),
            Power::ShutDown => shutdown(&["/s", "/t", "0"]),
            Power::Exit => piece::send(piece::PARENT, Message::Quit),
        }
    }
}

/// The programs at the left: the pinned ones that are installed, then the most used, with what they are.
pub fn favorites(apps: &[apps::App], used: &[usize], pins: &Pins) -> Vec<(usize, String)> {
    let mut all: Vec<(usize, String)> = Vec::new();
    for (name, note) in pins.apps() {
        if let Some(i) = apps.iter().position(|a| apps::is_called(&a.name, &name))
            && !all.iter().any(|f| f.0 == i)
        {
            all.push((i, note));
        }
    }
    for i in used {
        if !all.iter().any(|f| f.0 == *i) {
            all.push((*i, String::new()));
        }
    }
    all.truncate(9);
    all
}

impl Start {
    /// Out of its button, and back into it.
    fn moves(&self, ctx: &mut Context, up: bool) -> bool {
        if self.hwnd == 0 || shell::still() {
            return false;
        }
        let (r, wide) = (place(), 72.0 * desk::scale());
        let button = stage::Place { left: 0.0, right: wide, top: r.bottom as f32, bottom: r.bottom as f32 };
        ctx.stage = Some(if up {
            Show::quick(self.hwnd, Move::Rise(button), Then::Stay, 0.26)
        } else {
            Show::quick(self.hwnd, Move::Sink(button), Then::Hide, 0.18)
        });
        ctx.request_repaint();
        true
    }

    fn show(&mut self, ctx: &mut Context) {
        self.open = true;
        // It may still be on its way out, which must not be in the picture of what is behind.
        ctx.stage = None;
        self.go(ctx, Page::Main);
        if let Some(p) = pins::load() {
            self.pins = p;
        }
        // The screen can have changed, and there can be new programs.
        if let Some(h) = piece::find(piece::START) {
            piece::place_if_moved(h.0 as isize, place());
        }
        // shortcut: a picture from the moment Start opens, so a video behind it stands still. A live one needs a window of its own.
        let (all, px) = (place(), |v: f32| (v * desk::scale()).round() as i32);
        let frame = RECT { top: all.top + px(FRAME.min.y), right: all.left + px(FRAME.max.x), ..all };
        let new = picture::from_screen(frame).map(|p| p.blurred(2).upload(ctx));
        if let Some(old) = std::mem::replace(&mut self.behind, new) {
            ctx.remove_image(old);
        }
        if !self.moves(ctx, true) {
            ctx.empty = false;
        }
        ctx.show_window();
        self.load();
        self.load_me(ctx);
    }

    /// Each time, for it can have been changed.
    fn load_me(&mut self, ctx: &mut Context) {
        let new = crate::live::user_picture().and_then(|p| picture::from_path(&p, 96, SIIGBF_THUMBNAILONLY)).map(|p| p.upload(ctx));
        if let Some(old) = std::mem::replace(&mut self.me, new) {
            ctx.remove_image(old);
        }
    }

    fn hide(&mut self, ctx: &mut Context) {
        self.open = false;
        if !self.moves(ctx, false) {
            ctx.hide_window();
        }
    }

    pub fn go(&mut self, ctx: &mut Context, page: Page) {
        self.page = page;
        self.text.clear();
        self.chosen = 0;
        self.follow = true;
        ctx.set_focus(self.field);
        ctx.request_repaint();
    }

    fn load(&self) {
        apps::load(Some(self.icons.keys().cloned().collect()), self.found.0.clone(), piece::wake);
    }

    pub fn take_found(&mut self, ctx: &mut Context) -> bool {
        let mut any = false;
        for f in self.found.1.try_iter() {
            any = true;
            match f {
                Found::List(l, used) => {
                    let all = l.iter().enumerate().filter(|(_, a)| apps::runs(&a.id) && !a.name.to_lowercase().contains("uninstall"));
                    self.fresh = fresh::find(&all.map(|(i, a)| (a.id.as_str(), used.contains(&i))).collect::<Vec<_>>());
                    (self.apps, self.used) = (l, used);
                }
                Found::Drives(d) => self.drives = d,
                Found::Icon(id, p) => {
                    let turned = p.tilted().upload(ctx);
                    if let Some(old) = self.icons.insert(id, (p.upload(ctx), turned)) {
                        ctx.remove_image(old.0);
                        ctx.remove_image(old.1);
                    }
                }
            }
        }
        any
    }

    fn start(&mut self, ctx: &mut Context, i: usize) {
        self.hide(ctx);
        if let Some(n) = self.fresh.iter().position(|f| *f == self.apps[i].id) {
            fresh::opened(&self.fresh.remove(n));
        }
        apps::start(&self.apps[i]);
    }

    fn open(&mut self, ctx: &mut Context, what: &str) {
        self.hide(ctx);
        files::open(what);
    }

    fn power(&mut self, ctx: &mut Context, what: Power) {
        self.hide(ctx);
        end(what);
    }

    /// The programs or drives of a page with a list.
    fn rows(&self) -> Vec<usize> {
        match self.page {
            Page::Programs => apps::search(&self.apps, &self.text),
            Page::Top => self.used.iter().copied().take(10).collect(),
            Page::Drives => (0..self.drives.len()).collect(),
            _ => Vec::new(),
        }
    }

    fn choose(&mut self, ctx: &mut Context, i: usize) {
        if self.page == Page::Drives {
            let id = self.drives[i].id.clone();
            self.open(ctx, &id);
        } else {
            self.start(ctx, i);
        }
    }

    /// The search field has the keyboard, which is so unless the user went on with Tab.
    fn typing(&self, ctx: &Context) -> bool {
        self.field.is_some_and(|f| ctx.has_focus(f))
    }
}

/// The light of the row under the mouse, over the whole column and brightest at its lower edge.
fn band(ui: &mut Ui, b: Rect, level: f32) {
    let light = Color::hex(0x95D9FF);
    ui.painter().gradient(b, 0.0, light.alpha(0.12 * level), light.alpha(0.62 * level), vec2(0.0, 1.0));
}

/// This part of what is behind Start.
fn backdrop(ui: &mut Ui, behind: ImageId, part: Rect, radius: f32) {
    let at = |p: Vec2| vec2((p.x - FRAME.min.x) / FRAME.width(), (p.y - FRAME.min.y) / FRAME.height());
    ui.painter().image(part, radius, behind, Rect { min: at(part.min), max: at(part.max) }, Color::WHITE);
}

impl App for Start {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        self.hwnd = piece::dress(ctx, window, place(), false).map_or(0, |h| h.0 as isize);
        stage::alone(HWND(self.hwnd as _));
        // Its first frame comes with the first click.
        ctx.empty = true;
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        // SAFETY: a plain call. It only fails if COM is running already.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        self.art = look::art(ctx, [include_bytes!("../assets/start-background.png"), include_bytes!("../assets/start-parts.png")]).map(|[a, b]| (a, b));
        self.load();
        self.load_me(ctx);
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        if piece::received(Message::ToggleStart) {
            if self.open { self.hide(ctx) } else { self.show(ctx) }
        }
        if piece::received(Message::CloseStart) && self.open {
            self.hide(ctx);
        }
        self.take_found(ctx) || self.open || ctx.stage.is_some()
    }

    fn window_event(&mut self, ctx: &mut Context, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Focused(false) if self.open => self.hide(ctx),
            WindowEvent::CloseRequested => return true,
            _ => {}
        }
        false
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let rows = self.rows();
        // Before the field gets them, which would drop the focus.
        for (k, _) in ctx.input.keys.clone() {
            match k {
                Key::Down => self.chosen += 1,
                Key::Up => self.chosen = self.chosen.saturating_sub(1),
                Key::Escape if self.page == Page::Main => self.hide(ctx),
                Key::Escape => self.go(ctx, Page::Main),
                Key::Enter if self.typing(ctx) => {
                    if let Some(i) = rows.get(self.chosen) {
                        self.choose(ctx, *i);
                    }
                }
                _ => continue,
            }
            self.follow = true;
        }
        // The field would give up the keyboard.
        ctx.input.take_key(Key::Escape);
        self.chosen = self.chosen.min(rows.len().saturating_sub(1));

        region(ctx, "start", Rect::from_min_size(Vec2::ZERO, SIZE), |ui| {
            if let Some(behind) = self.behind {
                // Only the corner at the top right is round, so square parts cover the other three.
                let b = FRAME;
                let side = Rect { max: vec2(b.max.x - 10.0, b.max.y), ..b };
                let low = Rect { min: vec2(b.min.x, b.min.y + 10.0), ..b };
                for (part, radius) in [(b, 10.0), (side, 0.0), (low, 0.0)] {
                    backdrop(ui, behind, part, radius);
                }
            }
            if let Some((frame, _)) = self.art {
                ui.painter().image(Rect::from_min_size(Vec2::ZERO, SIZE), 0.0, frame, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            self.header(ui);
            let list = !matches!(self.page, Page::Main | Page::ShutDown | Page::LogOff);
            if self.page != Page::Main {
                self.cover(ui);
            }
            // The field is always there, out of sight on the other pages, so typing finds programs from everywhere.
            let at = if self.page == Page::Programs { vec2(12.0, 98.0) } else { vec2(12.0, -200.0) };
            let field = Rect::from_min_size(at, vec2(295.0, 28.0));
            let before = self.text.clone();
            let r = ui.in_rect("search", field, |ui| {
                ui.ctx.theme.control_height = 28.0;
                ui.ctx.theme.body_size = 13.0;
                ui.add(TextEdit::new(&mut self.text).hint("Search for\u{2026}").search().width(field.width()))
            });
            if self.field.is_none() {
                ui.ctx.set_focus(Some(r.id));
            }
            self.field = Some(r.id);
            if before != self.text {
                self.page = Page::Programs;
                self.chosen = 0;
                self.follow = true;
                ui.ctx.request_repaint();
            }
            match self.page {
                Page::Main => self.main(ui),
                Page::ShutDown => self.ask(ui, SHUT_DOWN),
                Page::LogOff => self.ask(ui, LOG_OFF),
                // The page changed in this frame, and its rows come with the next.
                _ if list => self.list(ui, &rows),
                _ => {}
            }
        });
    }
}

impl Start {
    /// A part of the design, at another place than there if `to` isn't `from`.
    fn part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some((_, parts)) = self.art {
            look::part(&mut ui.painter(), parts, SIZE, from, to);
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        self.part(ui, rect(0.0, 14.0, 80.0, 72.0), rect(0.0, 14.0, 80.0, 72.0));
        // In the frame of the design, in place of its flower. The picture is square, so a little is cut off at the top and the bottom.
        if let Some(me) = self.me {
            let b = rect(10.0, 23.0, 59.0, 51.0);
            let cut = (1.0 - b.height() / b.width()) / 2.0;
            ui.painter().image(b, 0.0, me, rect(0.0, cut, 1.0, 1.0 - 2.0 * cut), Color::WHITE);
            // The light that falls on it, as on the flower.
            let mut p = ui.painter();
            p.gradient(rect(12.0, 23.0, 17.0, 40.0), 0.0, Color::white(0.68), Color::white(0.0), vec2(0.0, 1.0));
            let mask = p.add_mask(b, 0.0, false, rust_glass::paint::Feather::default());
            p.with_mask(mask, |p| p.shadow(rect(2.0, 66.0, 24.0, 16.0), 8.0, 12.0, Color::white(0.6)));
        }
        // "Administrator" is as large as fits, and so are longer names.
        let name = self.name.clone();
        let wide = ui.layout_text(&name, &TextStyle::new(19.5).weight(Weight::Semibold)).size.x;
        look::soft_on(ui, &name, (19.5 * 125.0 / wide.max(1.0)).clamp(13.0, 19.5), Weight::Semibold, 79.0, 31.0, 128.0, &look::ON_HEAD);
        let link = |ui: &mut Ui, label: &str, size: f32, b: Rect, x: f32| {
            let r = look::press(ui, Id::new(("head", label)), label, b);
            look::glow(&mut ui.painter(), b, r.hovered as u8 as f32);
            look::soft_on(ui, label, size, Weight::Semibold, x, b.center().y - 1.0, 100.0, &look::ON_HEAD);
            ui.focus_ring(r.id, b, 3.0);
            r.clicked
        };
        if link(ui, "switch user", 11.5, rect(74.0, 43.0, 76.0, 22.0), 79.0) {
            self.power(ui.ctx, Power::Lock);
        }
        for (label, y, page) in [("shut down", 31.0, Page::ShutDown), ("log off", 59.0, Page::LogOff)] {
            if link(ui, label, 11.5, rect(209.0, y - 13.0, 102.0, 26.0), 240.0) {
                self.go(ui.ctx, page);
            }
            let button = rect(206.0, y - 13.0, 30.0, 27.0);
            // Level with the name. In the user's design they are lower.
            self.part(ui, button.translate(vec2(0.0, 5.0)), button);
        }
    }

    /// One row. Returns what happened to it.
    fn row(ui: &mut Ui, b: Rect, id: Id, label: &str, x: f32, chosen: bool) -> Response {
        Self::row_in(ui, b, id, label, Weight::Medium, x, chosen)
    }

    /// A newly installed program: on a white light, with a red star.
    fn new_row(ui: &mut Ui, b: Rect, id: Id, label: &str, chosen: bool) -> Response {
        let r = look::press(ui, id, &format!("{label}, new"), b);
        let level = ui.ctx.animate(id.with("level"), if chosen || r.hovered { 1.0 } else { 0.0 }, Tuning::SNAP);
        ui.painter().shadow(b.shrink2(vec2(8.0, 3.0)), 3.0, 7.0, Color::white(0.82 + 0.18 * level));
        let l = look::fit(ui, label, &TextStyle::new(TEXT).weight(Weight::Medium), b.width() - 74.0);
        let mut p = ui.painter();
        p.text(vec2(48.0, (b.center().y - l.size.y * 0.5).round()), &l, Color::hex(0x14306F));
        let star = vec2(48.0 + l.size.x + 11.0, b.center().y);
        for turn in 0..4 {
            let (y, x) = (turn as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let to = vec2(x, y) * 4.5;
            p.line(star - to, star + to, 1.6, Color::hex(0xD23B3B));
        }
        ui.focus_ring(id, b.shrink2(vec2(3.0, 1.0)), 3.0);
        r
    }

    fn row_in(ui: &mut Ui, b: Rect, id: Id, label: &str, weight: Weight, x: f32, chosen: bool) -> Response {
        let r = look::press(ui, id, label, b);
        let level = ui.ctx.animate(id.with("level"), if chosen { 1.0 } else { r.hovered as u8 as f32 * 0.8 }, Tuning::SNAP);
        band(ui, b, level);
        look::soft(ui, label, TEXT, weight, x, b.center().y, b.max.x - x - 6.0);
        ui.focus_ring(id, b.shrink2(vec2(3.0, 1.0)), 3.0);
        r
    }

    fn line(ui: &mut Ui, x: f32, y: f32) {
        let clear = |c: Color| c.alpha(0.0);
        for (dy, c) in [(0.0, Color::hex(0x2F5FA8).alpha(0.2)), (1.0, Color::hex(0xD6EAFF).alpha(0.7))] {
            ui.painter().gradient(rect(x, y + dy, 55.0, 1.0), 0.0, clear(c), c, vec2(1.0, 0.0));
            ui.painter().gradient(rect(x + 55.0, y + dy, 55.0, 1.0), 0.0, c, clear(c), vec2(1.0, 0.0));
        }
    }

    fn main(&mut self, ui: &mut Ui) {
        let (left, right) = (1.0, 160.0);
        let mut favorites = favorites(&self.apps, &self.used, &self.pins);
        // The newest program comes below the large ones. The others are marked under "All Programs".
        if let Some(new) = self.fresh.iter().find_map(|f| self.apps.iter().position(|a| a.id == *f))
            && !favorites.iter().any(|f| f.0 == new)
        {
            favorites.insert(favorites.len().min(LARGE), (new, String::new()));
            favorites.truncate(9);
        }
        for (n, (i, note)) in favorites.into_iter().enumerate() {
            let app = self.apps[i].clone();
            let icons = self.icons.get(&app.id).copied();
            let whole = rect(0.0, 0.0, 1.0, 1.0);
            let id = Id::new(("favorite", &app.id));
            let r = if n < LARGE {
                let b = rect(left, 96.0 + n as f32 * 45.0, 158.0, 45.0);
                let r = look::press(ui, id, &app.name, b);
                let level = ui.ctx.animate(id.with("level"), r.hovered as u8 as f32 * 0.8, Tuning::SNAP);
                band(ui, b, level);
                if let Some((_, turned)) = icons {
                    let at = rect(8.0, b.min.y + 7.5, 34.0, 34.0);
                    let floor = Rect::from_center_size(vec2(23.0, at.max.y - 4.0), vec2(22.0, 5.0));
                    ui.painter().shadow(floor, 2.5, 4.0, Color::hex(0x0A1E50).alpha(0.4));
                    ui.painter().image(at, 0.0, turned, whole, Color::WHITE);
                }
                let y = if note.is_empty() { b.center().y } else { b.min.y + 17.5 };
                look::soft(ui, &app.name, TEXT, Weight::Semibold, 48.0, y, 104.0);
                look::soft(ui, &note, 10.0, Weight::Medium, 48.0, b.min.y + 31.5, 104.0);
                ui.focus_ring(id, b.shrink2(vec2(3.0, 1.0)), 3.0);
                r
            } else {
                let b = rect(left, 243.0 + (n - LARGE) as f32 * LOW, 158.0, LOW);
                let r = if self.fresh.contains(&app.id) { Self::new_row(ui, b, id, &app.name, false) } else { Self::row(ui, b, id, &app.name, 48.0, false) };
                if let Some((icon, _)) = icons {
                    ui.painter().image(rect(14.0, b.min.y + 1.5, 24.0, 24.0), 0.0, icon, whole, Color::WHITE);
                }
                r
            };
            if r.clicked {
                self.start(ui.ctx, i);
            }
        }
        Self::line(ui, 25.0, 236.0);
        let b = rect(left, 406.0, 158.0, 40.0);
        let r = look::press(ui, Id::new("all"), "All Programs & Services", b);
        let level = ui.ctx.animate(Id::new("all").with("level"), r.hovered as u8 as f32 * 0.8, Tuning::SNAP);
        band(ui, b, level);
        look::soft(ui, "All Programs", TEXT, Weight::Medium, 48.0, 419.0, 80.0);
        look::soft(ui, "& Services", 10.0, Weight::Medium, 48.0, 434.0, 76.0);
        ui.focus_ring(r.id, b.shrink2(vec2(3.0, 1.0)), 3.0);
        if r.clicked {
            self.go(ui.ctx, Page::Programs);
        }
        self.part(ui, ARROW, ARROW);

        // The design has two folders of the user's here.
        let pinned = self.pins.0.iter().filter_map(|l| if let Line::Folder(p) = l { Some(p) } else { None });
        let named = |p: &std::path::PathBuf| (p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned(), p.to_string_lossy().into_owned());
        let others = [("My Downloads", "shell:Downloads"), ("My Videos", "shell:My Video")].map(|(n, p)| (n.to_string(), p.to_string()));
        let folders: Vec<(String, String)> = pinned.map(named).chain(others).take(2).collect();
        enum Do<'a> {
            Open(&'a str),
            Go(Page),
        }
        const BOLD: Weight = Weight::Semibold;
        const THIN: Weight = Weight::Medium;
        // The second number is where the icon is in the design.
        for (label, weight, y, icon, what) in [
            ("My Documents", BOLD, 96.0, 96.0, Do::Open("shell:Personal")),
            ("My Pictures", BOLD, 126.0, 126.0, Do::Open("shell:My Pictures")),
            ("My Music", BOLD, 156.0, 156.0, Do::Open("shell:My Music")),
            (&folders[0].0, THIN, 186.0, 186.0, Do::Open(&folders[0].1)),
            (&folders[1].0, THIN, 216.0, 186.0, Do::Open(&folders[1].1)),
            ("My Storage", THIN, 245.0, 0.0, Do::Go(Page::Drives)),
            ("Search", THIN, 280.0, 256.0, Do::Go(Page::Programs)),
            ("Control Panel", THIN, 307.0, 286.0, Do::Open(files::PANEL)),
            ("Help & Support", THIN, 334.0, 316.0, Do::Open("ms-contact-support:")),
            ("Run\u{2026}", THIN, 361.0, 346.0, Do::Open("shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}")),
            ("Windows Tour", THIN, 388.0, 376.0, Do::Open("https://www.microsoft.com/windows/windows-11")),
            ("Top 10 Tasks", THIN, 415.0, 406.0, Do::Go(Page::Top)),
        ] {
            let b = rect(right, y, 158.0, if y < 245.0 { ROW } else { LOW });
            let clicked = Self::row_in(ui, b, Id::new(("place", y as u32)), label, weight, 207.0, false).clicked;
            if icon == 0.0 {
                self.part(ui, ARROW, ARROW.translate(vec2(159.0, b.center().y - ARROW.center().y)));
            } else {
                self.part(ui, rect(170.0, icon, 32.0, ROW), rect(170.0, b.center().y - ROW / 2.0 + 1.0, 32.0, ROW));
            }
            match what {
                _ if !clicked => {}
                Do::Open(it) => self.open(ui.ctx, it),
                Do::Go(page) => self.go(ui.ctx, page),
            }
        }
        Self::line(ui, 184.0, 275.0);
    }

    /// One surface over both columns, for the pages that need the width, with the way back.
    fn cover(&mut self, ui: &mut Ui) {
        let b = Rect { min: vec2(1.0, 88.0), max: FRAME.max - vec2(1.0, 0.0) };
        let glass = if let Some(behind) = self.behind {
            // Over the line between the columns.
            backdrop(ui, behind, b, 0.0);
            0.8
        } else {
            1.0
        };
        ui.painter().gradient(b, 0.0, Color::hex(0x60A1F3).alpha(glass), Color::hex(0x3C7ACA).alpha(glass), vec2(0.0, 1.0));
        if Self::row(ui, rect(1.0, 424.0, 158.0, ROW), Id::new("back"), "Back", 40.0, false).clicked {
            self.go(ui.ctx, Page::Main);
        }
        // The same arrow, from right to left.
        if let Some((_, parts)) = self.art {
            let uv = Rect { min: vec2(ARROW.max.x / SIZE.x, ARROW.min.y / SIZE.y), max: vec2(ARROW.min.x / SIZE.x, ARROW.max.y / SIZE.y) };
            ui.painter().image(rect(9.0, 424.0, ARROW.width(), ARROW.height()), 0.0, parts, uv, Color::WHITE);
        }
    }

    fn ask(&mut self, ui: &mut Ui, choices: &[(&str, Power)]) {
        look::soft(ui, "Unsaved work can be lost.", TEXT, Weight::Medium, 24.0, 110.0, 280.0);
        for (n, (label, what)) in choices.iter().enumerate() {
            let b = rect(12.0, 130.0 + n as f32 * 36.0, 295.0, 34.0);
            if Self::row(ui, b, Id::new(("power", *label)), label, 24.0, false).clicked {
                self.power(ui.ctx, *what);
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, rows: &[usize]) {
        let programs = self.page != Page::Drives;
        let mut top = 98.0;
        match self.page {
            Page::Programs => top = 132.0,
            page => {
                let title = if page == Page::Top { "Your most used programs" } else { "my Storage" };
                look::soft(ui, title, 15.0, Weight::Medium, 16.0, 108.0, 280.0);
                top += 24.0;
            }
        }
        let list = Rect { min: vec2(4.0, top), max: vec2(FRAME.max.x - 4.0, if programs { 408.0 } else { 420.0 }) };
        if rows.is_empty() && !self.apps.is_empty() {
            look::soft(ui, "Nothing found.", TEXT, Weight::Medium, 16.0, top + 14.0, 280.0);
        }
        let (mut clicked, mut pin) = (None, None);
        ui.in_rect("list", list, |ui| {
            if std::mem::take(&mut self.follow) {
                let at = scroll_offset(ui, "programs");
                let (y, room) = (self.chosen as f32 * ROW, list.height() - ROW);
                let y = at.y.clamp((y - room).max(0.0), y);
                if y != at.y {
                    set_scroll_offset(ui, "programs", vec2(0.0, y));
                }
            }
            ui.spacing = 0.0;
            ScrollArea::new().id("programs").height(list.height()).show_rows(ui, ROW, rows.len(), |ui, shown| {
                for n in shown {
                    let app = if programs { &self.apps[rows[n]] } else { &self.drives[rows[n]] };
                    let b = ui.allocate(vec2(list.width() - 10.0, ROW));
                    let id = Id::new(("app", &app.id));
                    let new = programs && self.fresh.contains(&app.id);
                    let r = if new { Self::new_row(ui, b, id, &app.name, n == self.chosen) } else { Self::row(ui, b, id, &app.name, 48.0, n == self.chosen) };
                    if let Some((icon, _)) = self.icons.get(&app.id) {
                        ui.painter().image(rect(14.0, b.min.y + 3.0, 24.0, 24.0), 0.0, *icon, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                    }
                    if r.clicked {
                        clicked = Some(rows[n]);
                    }
                    if programs && r.secondary_clicked {
                        pin = Some(app.name.clone());
                    }
                }
            });
        });
        if programs {
            look::soft(ui, "Right-click to pin or unpin", 10.0, Weight::Medium, 16.0, 416.0, 280.0);
            if Self::row(ui, rect(160.0, 424.0, 158.0, ROW), Id::new("page"), "Show as a page", 207.0, false).clicked {
                self.open(ui.ctx, files::PROGRAMS);
            }
        }
        if let Some(name) = pin {
            match pins::edit(|p| p.toggle_app(&name)) {
                Ok(()) => self.pins = pins::load().unwrap_or_default(),
                Err(e) => eprintln!("can't write the pins: {e}"),
            }
            // Back to where the change shows.
            self.go(ui.ctx, Page::Main);
        }
        if let Some(i) = clicked {
            self.choose(ui.ctx, i);
        }
    }
}
