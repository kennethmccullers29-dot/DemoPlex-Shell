//! The list of music that comes out of the sidebar, as in the videos of 2002: songs to click, and the way to my Music.
//! It is always there, but only reads the music when it is opened for the first time.

mod card;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::winit::event::WindowEvent;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{FOLDERID_Music, SIIGBF_THUMBNAILONLY};

use crate::files::{self, pictures};
use crate::live::{self, Now, Order};
use crate::picture::{self, Picture};
use crate::piece::{self, Message};
use crate::player::{Player, Track};
use crate::shelf::{Entry, Kind};
use crate::songs::{self, Info, Library, Set, View};
use crate::stage::{self, Move, Show, Then};
use crate::{desk, look, pins, post, shell, side, window};

/// The window, and in it the frame, with room for the shadow. It ends at the sidebar.
pub const SIZE: Vec2 = vec2(268.0, 316.0);
const FRAME: Rect = Rect { min: vec2(16.0, 4.0), max: vec2(268.0, 296.0) };
const HEAD: f32 = 38.0;
const FOOT: f32 = 28.0;
/// The groove and arrows at the right of the list.
const BAR: f32 = 22.0;
const ROW: f32 = 22.0;
/// The size of the picture with the parts of my Music, of which this shows the note.
const SHEET: Vec2 = vec2(646.0, 420.0);
const DEEP: Color = Color::hex(0x13529D);
const INK: Color = Color::hex(0x4A5E7C);
/// What the arrow lets the user choose.
const VIEWS: [View; 4] = [View::Songs, View::Added, View::Played, View::Often];

enum News {
    Listed(Vec<Entry>),
    Playing(Option<Now>),
    /// The cover of what this belongs to.
    Cover(String, Option<Picture>),
    /// The last letters from this address.
    Letters(String, Result<Vec<post::Head>, String>),
}

pub struct Flyout {
    /// The parts of the windows, those of my Music, and letters.
    art: Option<[ImageId; 3]>,
    /// The contact that is shown in place of the music.
    pub card: Option<card::Card>,
    news: (Sender<News>, Receiver<News>),
    infos: Arc<Mutex<HashMap<PathBuf, (u64, Info)>>>,
    /// Songs and playlists in the folder, or `None` until it was read.
    all: Option<Vec<Entry>>,
    lib: Library,
    sets: Vec<Set>,
    pub view: View,
    pub choosing: bool,
    scroll: f32,
    player: Option<Player>,
    counted: u32,
    pub other: Option<Now>,
    orders: Option<Sender<Order>>,
    /// What the cover is of.
    cover: (String, Option<ImageId>),
    open: bool,
    hwnd: isize,
    /// The height of the tile, in pixels of the screen.
    top: i32,
    reads: bool,
}

impl Default for Flyout {
    fn default() -> Self {
        Flyout {
            art: None,
            card: None,
            news: channel(),
            infos: Default::default(),
            all: None,
            lib: Library { songs: Vec::new(), lists: Vec::new(), played: HashMap::new() },
            sets: Vec::new(),
            view: View::Songs,
            choosing: false,
            scroll: 0.0,
            player: None,
            counted: 0,
            other: None,
            orders: None,
            cover: Default::default(),
            open: false,
            hwnd: 0,
            top: 0,
            reads: false,
        }
    }
}

pub fn run() -> Result<(), String> {
    rust_glass::run(Options { visible: false, ..piece::options(piece::MUSIC) }, Flyout::default())
}

/// Next to the sidebar with its frame at `top`, or higher if it would not fit.
fn place(top: i32) -> RECT {
    let (free, px) = (desk::free_area(desk::screen(), desk::scale(), true), |v: f32| (v * desk::scale()).round() as i32);
    let top = (top - px(FRAME.min.y)).min(free.bottom - px(SIZE.y)).max(free.top);
    RECT { left: free.right - px(SIZE.x), right: free.right, top, bottom: top + px(SIZE.y) }
}

impl Flyout {
    /// Reads the music in this folder, and from then on whatever changes there.
    pub fn read(&mut self, folder: PathBuf) {
        self.reads = true;
        let (to, infos) = (self.news.0.clone(), self.infos.clone());
        let now = self.news.0.clone();
        self.orders = Some(live::follow(move |n| {
            let ok = now.send(News::Playing(n)).is_ok();
            piece::wake();
            ok
        }));
        std::thread::spawn(move || {
            pictures::collect(
                vec![folder],
                |e| e.kind == Kind::Music || songs::is_list(&e.path),
                |e| songs::is_list(&e.path) || infos.lock().unwrap().get(&e.path).is_some_and(|i| i.0 == e.changed),
                |e| {
                    let song = shell::song(&e.path);
                    infos.lock().unwrap().insert(e.path.clone(), (e.changed, song));
                },
                || true,
                |all| {
                    let ok = to.send(News::Listed(all)).is_ok();
                    piece::wake();
                    ok
                },
            )
        });
    }

    fn arrange(&mut self) {
        let infos = self.infos.lock().unwrap();
        let about = |e: &Entry| match infos.get(&e.path) {
            Some(i) => i.1.clone(),
            None => Info { title: e.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), ..Default::default() },
        };
        self.lib.songs = self.all.iter().flatten().filter(|e| !songs::is_list(&e.path)).map(|e| (e.clone(), about(e))).collect();
        self.lib.played = songs::load_played();
        self.sets = self.lib.sets(self.view, "", None, songs::Order::Artist);
    }

    pub fn hear(&mut self, ctx: &mut Context) -> bool {
        let news: Vec<News> = self.news.1.try_iter().collect();
        let any = !news.is_empty();
        for n in news {
            match n {
                News::Listed(all) => {
                    self.all = Some(all);
                    self.arrange();
                }
                News::Playing(n) => self.other = n,
                News::Cover(key, picture) if key == self.cover.0 => {
                    let new = picture.map(|p| p.upload(ctx));
                    if let Some(old) = std::mem::replace(&mut self.cover.1, new) {
                        ctx.remove_image(old);
                    }
                }
                News::Cover(..) => {}
                News::Letters(from, found) => self.take_letters(from, found),
            }
        }
        let counted = self.player.as_ref().map_or(0, |p| p.counts());
        if std::mem::replace(&mut self.counted, counted) != counted && self.view != View::Songs {
            self.arrange();
        }
        any
    }

    /// Out of the sidebar, and back into it.
    fn moves(&self, ctx: &mut Context, out: bool) -> bool {
        if self.hwnd == 0 || shell::still() {
            return false;
        }
        ctx.stage = Some(if out { Show::quick(self.hwnd, Move::Fly, Then::Stay, 0.35) } else { Show::quick(self.hwnd, Move::Leave, Then::Hide, 0.16) });
        ctx.request_repaint();
        true
    }

    fn show(&mut self, ctx: &mut Context, top: i32) {
        (self.open, self.choosing) = (true, false);
        self.top = top;
        // It may still be on its way out.
        ctx.stage = None;
        if self.view != View::Songs {
            self.arrange();
        }
        if self.card.is_none()
            && !self.reads
            && let Some(f) = shell::known(&FOLDERID_Music)
        {
            self.read(f);
        }
        piece::place_if_moved(self.hwnd, place(self.top));
        if !self.moves(ctx, true) {
            ctx.empty = false;
        }
        ctx.show_window();
    }

    fn hide(&mut self, ctx: &mut Context) {
        self.open = false;
        if !self.moves(ctx, false) {
            ctx.hide_window();
        }
    }

    /// The song of our own player and whether it plays, unless another app is louder.
    fn own(&self) -> Option<(Track, bool)> {
        let p = self.player.as_ref()?;
        let track = p.track()?;
        let plays = p.plays();
        (plays || self.other.as_ref().is_none_or(|o| !o.plays || o.title == track.title)).then_some((track, plays))
    }

    fn play(&mut self, at: usize) {
        if self.player.is_none() {
            match Player::new(piece::wake) {
                Ok(p) => self.player = Some(p),
                Err(e) => return eprintln!("can't play music: {e}"),
            }
        }
        let track = |s: &Set| {
            let (e, i) = &self.lib.songs[s.songs[0]];
            Track { path: e.path.clone(), title: i.title.clone(), artist: i.artist.clone(), album: i.album.clone() }
        };
        self.player.as_ref().unwrap().play(self.sets.iter().map(track).collect(), at);
    }

    /// Gets the cover of what is playing.
    fn want_cover(&mut self, ctx: &mut Context, key: String, from: Option<PathBuf>, given: &[u8]) {
        if self.cover.0 == key {
            return;
        }
        if let Some(old) = std::mem::replace(&mut self.cover, (key.clone(), None)).1 {
            ctx.remove_image(old);
        }
        let (to, given) = (self.news.0.clone(), given.to_vec());
        shell::aside(move || {
            let cover = from.map_or_else(|| picture::from_png(&given).ok(), |p| picture::from_path(&p, 96, SIIGBF_THUMBNAILONLY));
            let _ = to.send(News::Cover(key, cover.filter(|c| c.width.min(c.height) > 0).map(|c| c.square(48))));
            piece::wake();
        });
    }

    /// One row of the list, with the cover if it plays.
    fn row(&self, ui: &mut Ui, b: Rect, id: Id, label: &str, name: &str, time: &str, now: bool) -> bool {
        let r = look::press(ui, id, label, b);
        let level = ui.ctx.animate(id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
        if now || level > 0.0 {
            let strong = if now { 0.75 } else { 0.4 * level };
            let (edge, middle) = (Color::hex(0xD5ECFD).alpha(strong), Color::hex(0x9AD0F5).alpha(strong));
            let half = |x: f32| rect(b.min.x + x, b.min.y, b.width() / 2.0, b.height());
            ui.painter().gradient(half(0.0), 0.0, edge, middle, vec2(1.0, 0.0));
            ui.painter().gradient(half(b.width() / 2.0), 0.0, middle, edge, vec2(1.0, 0.0));
        }
        if now {
            let to = Rect::from_center_size(vec2(b.min.x + 15.0, b.center().y), Vec2::splat(18.0));
            match (self.cover.1, self.art) {
                (Some(c), _) => {
                    ui.painter().shadow(to.translate(vec2(0.0, 1.0)), 0.0, 3.0, Color::black(0.4));
                    ui.painter().image(to, 0.0, c, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                }
                (_, Some(a)) => look::part(&mut ui.painter(), a[1], SHEET, rect(12.0, 210.0, 164.0, 164.0), to),
                _ => {}
            }
        }
        let style = TextStyle::new(11.0).weight(if now { Weight::Semibold } else { Weight::Medium });
        let color = if now { DEEP } else { INK };
        let l = ui.layout_text(time, &style);
        let end = b.max.x - 8.0 - l.size.x;
        ui.painter().text(vec2(end, (b.center().y - l.size.y / 2.0).round()), &l, color);
        let l = look::fit(ui, name, &style, end - b.min.x - 38.0);
        ui.painter().text(vec2(b.min.x + 30.0, (b.center().y - l.size.y / 2.0).round()), &l, color);
        ui.focus_ring(id, b.shrink(1.0), 2.0);
        r.clicked
    }

    fn list(&mut self, ui: &mut Ui, area: Rect) {
        let own = self.own();
        // What another app plays is above the songs.
        let other = if own.is_none() { self.other.clone() } else { None };
        match (&own, &other) {
            (Some((t, _)), _) => self.want_cover(ui.ctx, t.path.to_string_lossy().into_owned(), Some(t.path.clone()), &[]),
            // The cover often comes later than the title.
            (_, Some(o)) => self.want_cover(ui.ctx, format!("{}\n{}\n{}", o.title, o.artist, o.cover.len()), None, &o.cover),
            _ => {}
        }
        let whole = ui.clip;
        ui.clip = area;
        let mut y = area.min.y + 2.0 - self.scroll;
        let name = |artist: &str, title: &str| if artist.is_empty() { title.to_string() } else { format!("{artist} - {title}") };
        if let Some(o) = &other {
            let label = format!("{} {}", if o.plays { "Pause" } else { "Play" }, o.title);
            let b = rect(area.min.x, y, area.width(), ROW);
            if self.row(ui, b, Id::new("other"), &label, &name(&o.artist, &o.title), if o.plays { "playing" } else { "paused" }, true)
                && let Some(to) = &self.orders
            {
                let _ = to.send(Order::PlayOrPause);
            }
            y += ROW + 4.0;
            ui.painter().fill(rect(area.min.x + 8.0, y - 2.5, area.width() - 16.0, 1.0), 0.0, DEEP.alpha(0.2));
        }
        if self.sets.is_empty() {
            let why = match (&self.all, self.view) {
                (None, _) => "Looking for your music\u{2026}",
                (Some(all), _) if all.is_empty() => "There is no music in my Music yet.",
                (_, View::Played | View::Often) => "Songs that you play are shown here.",
                _ => "Nothing is here.",
            };
            look::line(ui, why, 11.0, Weight::Medium, INK, area.min.x + 12.0, y + ROW / 2.0);
            y += ROW;
        }
        let mut clicked = None;
        for (n, set) in self.sets.iter().enumerate() {
            let b = rect(area.min.x, y, area.width(), ROW);
            y += ROW;
            if !b.intersects(&area) {
                continue;
            }
            let (e, i) = &self.lib.songs[set.songs[0]];
            let now = own.as_ref().is_some_and(|o| o.0.path == e.path);
            let time = if i.length > 0 { songs::time(i.length) } else { String::new() };
            let label = format!("{} {}", if now { "Play or pause" } else { "Play" }, i.title);
            if self.row(ui, b, Id::new(("song", n)), &label, &name(&i.artist, &i.title), &time, now) {
                clicked = Some((n, now));
            }
        }
        ui.clip = whole;
        match (clicked, &self.player) {
            (Some((_, true)), Some(p)) => p.toggle(),
            (Some((n, _)), _) => self.play(n),
            _ => {}
        }
        let height = y + self.scroll - area.min.y + 2.0;
        if let Some([parts, ..]) = self.art {
            window::bar(ui, parts, 0, area.max.x + 1.0, area, (area.min.y + 10.0, area.max.y - 10.0), height, &mut self.scroll);
        }
    }

    /// What the arrow in the heading opens, in place of the songs.
    fn choices(&mut self, ui: &mut Ui, area: Rect) {
        for (n, view) in VIEWS.into_iter().enumerate() {
            let b = rect(area.min.x, area.min.y + 2.0 + n as f32 * ROW, area.width(), ROW);
            if self.row(ui, b, Id::new(("view", n)), view.word(), view.word(), if view == self.view { "\u{2713}" } else { "" }, false) {
                (self.view, self.choosing, self.scroll) = (view, false, 0.0);
                self.arrange();
                ui.ctx.request_repaint();
            }
        }
    }
}

impl App for Flyout {
    fn window_created(&mut self, ctx: &mut Context, window: &Host) {
        self.hwnd = piece::dress(ctx, window, place(0), false).map_or(0, |h| h.0 as isize);
        stage::alone(HWND(self.hwnd as _));
        // Its first frame comes with the first click.
        ctx.empty = true;
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.art = look::art(ctx, [window::PARTS, include_bytes!("../assets/files-music.png"), side::LETTERS]);
    }

    fn woken(&mut self, ctx: &mut Context) -> bool {
        if piece::received(Message::ToggleMusic) {
            if self.open && self.card.is_none() {
                self.hide(ctx);
            } else {
                self.card = None;
                self.show(ctx, piece::GIVEN.load(Ordering::Relaxed) as i32);
            }
        }
        if piece::received(Message::ToggleCard) {
            let given = piece::GIVEN.load(Ordering::Relaxed) as usize;
            let (at, top) = (given >> 16, (given & 0xFFFF) as i32);
            if self.open && self.card.as_ref().is_some_and(|c| c.at == at) {
                self.hide(ctx);
            } else if let Some(p) = pins::load().and_then(|p| p.people().nth(at).cloned()) {
                self.meet(at, p);
                self.show(ctx, top);
            }
        }
        if piece::received(Message::CloseMusic) && self.open {
            self.hide(ctx);
        }
        self.hear(ctx);
        self.open || ctx.stage.is_some()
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
        if ctx.input.take_key(Key::Escape) {
            if self.choosing && self.card.is_none() { self.choosing = false } else { self.hide(ctx) }
        }
        region(ctx, "music", Rect::from_min_size(Vec2::ZERO, SIZE), |ui| {
            let f = FRAME;
            let down = vec2(0.0, 1.0);
            let bar = if self.card.is_none() { BAR } else { 0.0 };
            let list = Rect { min: f.min + vec2(2.0, HEAD), max: f.max - vec2(bar + 2.0, FOOT) };
            {
                let mut p = ui.painter();
                p.shadow(f.translate(vec2(-1.0, 4.0)), 0.0, 12.0, Color::hex(0x00143C).alpha(0.5));
                p.gradient(f, 0.0, Color::hex(0x4C86E0), Color::hex(0x3B6FC9), down);
                // The heading is dark at the left and light towards the sidebar.
                let head = Rect { max: vec2(f.max.x, f.min.y + HEAD - 3.0), ..f };
                p.gradient(head, 0.0, Color::hex(0x2A5FC0), Color::hex(0x5B8DDD), vec2(1.0, 0.0));
                p.gradient(Rect { max: vec2(f.max.x, f.min.y + 14.0), ..f }, 0.0, Color::white(0.18), Color::white(0.0), down);
                p.gradient(rect(f.min.x, head.max.y, f.width(), 3.0), 0.0, Color::hex(0x9CC6FA), Color::hex(0x3F78D3), down);
                p.gradient(list, 0.0, Color::WHITE, Color::hex(0xE3EAF6), down);
                p.gradient(rect(list.min.x, list.min.y, list.width(), 5.0), 0.0, Color::hex(0x1C4A94).alpha(0.22), Color::hex(0x1C4A94).alpha(0.0), down);
                if self.card.is_none() {
                    p.gradient(Rect { min: vec2(list.max.x, list.min.y), max: vec2(f.max.x, list.max.y) }, 0.0, Color::hex(0x5E8CD2), Color::hex(0x7BA3DE), vec2(1.0, 0.0));
                }
                p.stroke(f.shrink(0.5), 0.0, 1.0, Color::hex(0x8DB8F2).alpha(0.9));
                if let (Some([_, music, _]), None) = (self.art, &self.card) {
                    look::part(&mut p, music, SHEET, rect(12.0, 210.0, 164.0, 164.0), rect(f.min.x + 4.0, f.min.y + 1.0, 36.0, 36.0));
                }
            }
            let y = f.min.y + 19.0;
            let (mut x, light) = (f.min.x + 42.0, Color::hex(0xDCEBFF));
            for (text, weight, color) in [("my ", Weight::Regular, light), ("Music", Weight::Semibold, Color::WHITE)].into_iter().filter(|_| self.card.is_none()) {
                let l = ui.layout_text(text, &TextStyle::new(15.0).weight(weight));
                look::shaded(&mut ui.painter(), &l, vec2(x, (y - l.size.y / 2.0).round()), color, &look::ON_SIDE);
                x += l.size.x;
            }
            for (label, x) in [("Choose the songs", f.max.x - 36.0), ("Close", f.max.x - 14.0)].into_iter().skip(self.card.is_some() as usize) {
                let c = vec2(x, f.min.y + 14.0);
                let b = Rect::from_center_size(c, Vec2::splat(19.0));
                let r = look::press(ui, Id::new(label), label, b);
                look::glow(&mut ui.painter(), b, r.hovered as u8 as f32);
                ui.focus_ring(r.id, b, 3.0);
                let mut p = ui.painter();
                if label == "Close" {
                    for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                        p.line(c - d, c + d, 1.8, light);
                    }
                } else {
                    // A triangle, line by line.
                    for i in 0..5 {
                        p.fill(rect(c.x - 5.0 + i as f32, c.y - 2.0 + i as f32, 10.0 - 2.0 * i as f32, 1.0), 0.0, light);
                    }
                }
                drop(p);
                if r.clicked && label == "Close" {
                    self.hide(ui.ctx);
                } else if r.clicked {
                    self.choosing = !self.choosing;
                }
            }
            if self.card.is_some() {
                self.draw_card(ui, f, list);
            } else if self.choosing {
                self.choices(ui, list);
            } else {
                self.list(ui, list);
            }
            let who = self.card.as_ref().map(|c| c.at);
            let (page, label) = if who.is_some() { ("my Contacts", "Go to my Contacts") } else { ("my Music", "Go to my Music") };

            let foot = Rect { min: vec2(f.min.x + 1.0, list.max.y), max: f.max - vec2(1.0, 1.0) };
            let r = look::press(ui, Id::new("go"), label, foot);
            let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
            ui.painter().gradient(foot, 0.0, Color::hex(0x79C4FB).alpha(0.75 * level), Color::hex(0x4C93EC).alpha(0.75 * level), down);
            ui.focus_ring(r.id, foot, 2.0);
            let texts = [("Go to ", Weight::Regular), (page, Weight::Semibold)].map(|(t, w)| ui.layout_text(t, &TextStyle::new(12.0).weight(w)));
            let wide: f32 = texts.iter().map(|l| l.size.x).sum();
            let (mut x, c) = ((foot.center().x - wide / 2.0).round(), foot.center().y);
            for i in 0..5 {
                ui.painter().fill(rect(x - 12.0 + i as f32, c - 5.0 + i as f32, 1.0, 10.0 - 2.0 * i as f32), 0.0, Color::hex(0x9BDCFF));
            }
            for l in texts {
                look::shaded(&mut ui.painter(), &l, vec2(x, (c - l.size.y / 2.0).round()), Color::WHITE, &look::ON_SIDE);
                x += l.size.x;
            }
            if r.clicked {
                match who {
                    Some(at) => files::show(Some(std::path::Path::new(&format!("{}:{at}", files::CONTACTS)))),
                    None => files::open("shell:My Music"),
                }
                self.hide(ui.ctx);
            }
        });
    }
}
