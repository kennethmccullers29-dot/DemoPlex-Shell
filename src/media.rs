//! The small Media Player, after the one of 2002: a dial whose needle shows how far the song is, bars that move with the
//! music, and a round knob for the volume. Behind the dial is the cover of the album, at both sides.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use rust_glass::WindowIcon;
use rust_glass::accessibility::Role;
use rust_glass::context::Waker;
use rust_glass::input::Key;
use rust_glass::Painter;
use rust_glass::paint::Feather;
use rust_glass::prelude::*;
use rust_glass::winit::window::{Window as Host, WindowButtons};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::{FOLDERID_Music, SIIGBF_THUMBNAILONLY};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use crate::look::ON_WINDOW;
use crate::picture::{self, Picture};
use crate::player::{Player, Track};
use crate::shelf::{self, Kind};
use crate::spectrum::{self, BARS};
use crate::window::{self, NEAR, PARTS};
use crate::{files, look, pins, piece, shell, songs};

/// Of the window itself. No other program has it, so an older player can be found by it.
const TITLE: &str = "LongDays Media Player";
pub const ICON: &[u8] = include_bytes!("../assets/player-icon.png");
pub const SIZE: Vec2 = vec2(358.0, 283.0);
/// The screen in the window, whose picture has two pixels for each point.
const SCREEN: Rect = Rect { min: vec2(33.0, 31.0), max: vec2(282.0, 163.0) };
/// On the screen: where the needle is fastened, and the circle with the arc, which has a gap at each quarter.
pub const PIVOT: Vec2 = vec2(131.0, 131.0);
const CIRCLE: (Vec2, f32) = (vec2(127.0, 261.0), 204.0);
const ARC: (f32, f32) = (2.0, 250.0);
const NEEDLE: f32 = 131.0;
const KNOB: Vec2 = vec2(163.5, 203.0);

/// The way from the pivot to where the needle points, at this part of the song.
pub fn needle(part: f32) -> Vec2 {
    let x = ARC.0 + (ARC.1 - ARC.0) * part.clamp(0.0, 1.0);
    let (c, r) = CIRCLE;
    let to = vec2(x, c.y - (r * r - (x - c.x) * (x - c.x)).sqrt()) - PIVOT;
    to * (1.0 / to.x.hypot(to.y))
}

/// The part of the song that a point on the screen belongs to.
pub fn part_at(p: Vec2) -> f32 {
    let to = p - PIVOT;
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..16 {
        let middle = (low + high) / 2.0;
        let n = needle(middle);
        // Whether the point is further right than the needle would be.
        if n.x * to.y - n.y * to.x > 0.0 { low = middle } else { high = middle }
    }
    (low + high) / 2.0
}

/// What is behind the dial: blue light, the cover at both sides, the arc, and the shine of the glass.
pub fn backdrop(cover: Option<&Picture>) -> Picture {
    let size = SCREEN.size();
    let (w, h) = (size.x as u32 * 2, size.y as u32 * 2);
    let cover = cover.map(|c| c.square(h));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let smooth = |x: f32, from: f32, to: f32| {
        let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for y in 0..h {
        for x in 0..w {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5) * 0.5;
            let (side, down) = ((p.x - size.x / 2.0).abs() / (size.x / 2.0), p.y / size.y);
            let mut c = [0x37, 0x5C, 0xCB].map(|v| v as f32);
            let mut mix = |to: u32, part: f32| (0..3).for_each(|i| c[i] += ((to >> (16 - 8 * i) & 0xFF) as f32 - c[i]) * part);
            mix(0x2B86CC, 0.75 * smooth(side, 0.25, 0.9));
            mix(0x142F78, 0.55 * smooth(down, 0.35, 1.0));
            if let Some(cover) = &cover {
                // A little of it is outside. The right one is a mirror of the left one.
                let from = x.min(w - 1 - x) + h / 10;
                if from < h {
                    let q = &cover.rgba[((y * h + from) * 4) as usize..][..4];
                    let level = q[3] as f32 / 255.0 * 0.84 * (1.0 - smooth(side, 0.95, 0.12));
                    mix((q[0] as u32) << 16 | (q[1] as u32) << 8 | q[2] as u32, level);
                }
            }
            // Rays from the pivot.
            let to = p - PIVOT;
            let turn = to.x.atan2(-to.y).to_degrees();
            for (from, wide) in [(-31.0, 9.0), (-47.0, 4.0), (17.0, 5.0), (37.0, 13.0)] {
                let inside = smooth(turn, from - 0.4, from + 0.4) * (1.0 - smooth(turn, from + wide - 0.4, from + wide + 0.4));
                mix(0xFFFFFF, 0.12 * inside * (1.0 - down * 0.7));
            }
            // For what is written there.
            mix(0x0D2560, 0.5 * smooth(p.y, 100.0, 124.0));
            let (o, r) = CIRCLE;
            let ring = 1.0 - smooth(((p - o).x.hypot((p - o).y) - r).abs(), 2.2, 3.0);
            let quarter = (ARC.1 - ARC.0) / 4.0;
            let gap = (1..4).map(|n| (p.x - ARC.0 - quarter * n as f32).abs()).fold(f32::MAX, f32::min);
            mix(0xDCE8FF, 0.42 * ring * smooth(gap, 1.2, 2.0));
            mix(0xFFFFFF, 0.62 * (1.0 - smooth(((p.x - 212.0) / 36.0).hypot((p.y - 4.0) / 30.0), 0.0, 1.2)));
            mix(0xFFFFFF, 0.16 * (1.0 - smooth(p.y, 0.0, 9.0)));
            let edge = p.x.min(p.y).min(size.x - p.x).min(size.y - p.y);
            mix(0x06163F, 0.45 * (1.0 - smooth(edge, 0.0, 3.5)));
            rgba.extend(c.map(|v| v.round() as u8));
            rgba.push(255);
        }
    }
    Picture { width: w, height: h, rgba }
}

fn list() -> PathBuf {
    pins::file().with_file_name("playing.m3u8")
}

/// Opens the player with these songs, or with all of my Music if there are none. It starts with one of them, at this second.
pub fn show(tracks: &[Track], at: usize, from: f32) {
    if tracks.is_empty() {
        files::start(&["player".into()]);
        return;
    }
    let text: String = tracks.iter().map(|t| format!("{}\r\n", t.path.display())).collect();
    let file = list();
    let kept = std::fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|_| std::fs::write(&file, text));
    match kept {
        Ok(()) => _ = files::start(&["player".into(), file.into(), at.to_string().into(), from.to_string().into()]),
        Err(e) => eprintln!("can't pass the songs on: {e}"),
    }
}

pub fn run(from: Option<(&str, &str, &str)>) -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { OleInitialize(None) };
    let start = from.map(|(list, at, from)| {
        let number = |e: &str| format!("not a number: {e}");
        Ok::<_, String>((songs::read_list(Path::new(list)), at.parse::<usize>().map_err(|_| number(at))?, from.parse::<f32>().map_err(|_| number(from))?))
    });
    // One player is enough: the older one goes, and its music with it.
    if let Some(h) = piece::find(TITLE) {
        // SAFETY: a plain call. A stale handle only makes it fail.
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    let icon = picture::from_png(ICON).ok().map(|p| WindowIcon { width: p.width, height: p.height, rgba: p.rgba });
    let media = Media::new(start.transpose()?);
    rust_glass::run(Options { size: (SIZE.x, SIZE.y), min_size: (SIZE.x, SIZE.y), icon, ..piece::options(TITLE) }, media)
}

enum News {
    Songs(Vec<PathBuf>),
    /// What is behind the dial for this song.
    Behind(PathBuf, Picture),
}

pub struct Media {
    pub player: Option<Player>,
    /// Songs that wait for the user to start them, and the first of them.
    pub waits: Vec<Track>,
    at: usize,
    /// Where the first song goes on, once Windows has opened it.
    seek: Option<f32>,
    starts: bool,
    reads: bool,
    error: Option<String>,
    /// The song that the cover and the bars are of.
    about: PathBuf,
    behind: Option<ImageId>,
    pub heard: Arc<Mutex<Vec<[u8; BARS]>>>,
    stop: Arc<AtomicBool>,
    pub level: [f32; BARS],
    peaks: [f32; BARS],
    /// What Windows said last about the time, and when.
    told: (f32, f64),
    pub volume: f32,
    /// The direction in which the knob was held.
    turned: Option<f32>,
    /// How far the title has run, and since when it is there.
    since: f64,
    news: (Sender<News>, Receiver<News>),
    waker: Option<Waker>,
    art: Option<[ImageId; 2]>,
    hwnd: isize,
}

fn track(path: PathBuf) -> Track {
    // The player asks for the title when it is its turn.
    Track { path, ..Default::default() }
}

impl Media {
    /// With songs, the first one to play, and where to start in it.
    pub fn new(start: Option<(Vec<PathBuf>, usize, f32)>) -> Media {
        let (starts, (files, at, from)) = (start.is_some(), start.unwrap_or_default());
        Media {
            player: None,
            at: at.min(files.len().saturating_sub(1)),
            waits: files.into_iter().map(track).collect(),
            seek: Some(from).filter(|s| *s > 0.0 && s.is_finite()),
            starts,
            reads: false,
            error: None,
            about: PathBuf::new(),
            behind: None,
            heard: Default::default(),
            stop: Default::default(),
            level: [0.0; BARS],
            peaks: [0.0; BARS],
            told: (0.0, 0.0),
            volume: 1.0,
            turned: None,
            since: 0.0,
            news: channel(),
            waker: None,
            art: None,
            hwnd: 0,
        }
    }

    pub fn track(&self) -> Option<Track> {
        self.player.as_ref().and_then(|p| p.track()).or_else(|| self.waits.get(self.at).cloned())
    }

    fn plays(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.plays())
    }

    pub fn play_or_pause(&mut self) {
        if let Some(p) = &self.player {
            return p.toggle();
        }
        if self.waits.is_empty() {
            return;
        }
        let waker = self.waker.clone();
        match Player::new(move || waker.iter().for_each(|w| w.wake())) {
            Ok(p) => {
                p.set_volume(self.volume);
                p.play(std::mem::take(&mut self.waits), self.at);
                self.player = Some(p);
            }
            Err(e) => self.error = Some(format!("Windows can\u{2019}t play music: {}", e.message())),
        }
    }

    fn step(&mut self, by: isize) {
        match &self.player {
            Some(p) if by < 0 => p.previous(),
            Some(p) => p.step(by),
            None => self.at = self.at.saturating_add_signed(by).min(self.waits.len().saturating_sub(1)),
        }
    }

    fn turn(&mut self, by: f32) {
        self.volume = (self.volume + by).clamp(0.0, 1.0);
        if let Some(p) = &self.player {
            p.set_volume(self.volume);
        }
    }

    /// Where the song is and how long it is. Windows says it only a few times in a second.
    fn time(&mut self, now: f64) -> (f32, f32) {
        let Some(p) = &self.player else { return (0.0, 0.0) };
        let (at, length) = p.time();
        if at != self.told.0 {
            self.told = (at, now);
        }
        let since = if p.plays() { ((now - self.told.1) as f32).min(0.5) } else { 0.0 };
        ((at + since).min(length.max(at)), length)
    }

    fn hear(&mut self, ctx: &mut Context) {
        if !std::mem::replace(&mut self.reads, true) && self.waits.is_empty() && !self.starts {
            let (to, waker) = (self.news.0.clone(), self.waker.clone());
            shell::aside(move || {
                let mut all = Vec::new();
                shelf::search(shell::known(&FOLDERID_Music).into_iter().collect(), |e| e.kind == Kind::Music && !songs::is_list(&e.path), 50_000, |more| {
                    all.extend(more.into_iter().map(|e| e.path));
                    true
                });
                all.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
                let _ = to.send(News::Songs(all));
                waker.iter().for_each(|w| w.wake());
            });
        }
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Songs(all) if self.player.is_none() => self.waits = all.into_iter().map(track).collect(),
                News::Songs(_) => {}
                News::Behind(path, p) if path == self.about => {
                    if let Some(old) = self.behind.replace(p.upload(ctx)) {
                        ctx.remove_image(old);
                    }
                }
                News::Behind(..) => {}
            }
        }
        let path = self.track().map(|t| t.path).unwrap_or_default();
        if path != self.about || self.behind.is_none() && self.since == 0.0 {
            self.since = ctx.time.max(f64::MIN_POSITIVE);
            self.about = path.clone();
            self.stop.store(true, Ordering::Relaxed);
            (self.stop, self.heard) = Default::default();
            let (to, waker, stop, heard) = (self.news.0.clone(), self.waker.clone(), self.stop.clone(), self.heard.clone());
            let song = path.clone();
            shell::aside(move || {
                let cover = picture::from_path(&song, 512, SIIGBF_THUMBNAILONLY).filter(|c| c.width.min(c.height) > 0);
                let _ = to.send(News::Behind(song, backdrop(cover.as_ref())));
                waker.iter().for_each(|w| w.wake());
            });
            if !path.as_os_str().is_empty() {
                std::thread::spawn(move || {
                    if let Err(e) = spectrum::read(&path, &stop, &heard) {
                        eprintln!("no bars for this song: {}", e.message());
                    }
                });
            }
        }
        if let (Some(to), Some(p)) = (self.seek, &self.player)
            && p.time().1 > 0.0
        {
            p.seek(to);
            self.seek = None;
        }
    }

    /// The bars follow the music, and what falls down is slower than what jumps up. Returns whether something still moves.
    pub fn follow(&mut self, at: f32, plays: bool, dt: f32) -> bool {
        let now = if plays { self.heard.lock().unwrap().get((at.max(0.0) * spectrum::RATE as f32) as usize).copied() } else { None };
        for (i, v) in now.unwrap_or([0; BARS]).into_iter().enumerate() {
            let v = v as f32 / 255.0;
            self.level[i] = v.max(self.level[i] - 2.6 * dt);
            self.peaks[i] = self.level[i].max(self.peaks[i] - 0.45 * dt);
        }
        plays || self.peaks.iter().any(|p| *p > 0.0)
    }

    fn screen(&mut self, ui: &mut Ui, s: Rect, now: (f32, f32)) {
        let whole = ui.clip;
        ui.clip = s.intersect(whole);
        let o = s.min;
        if let Some(b) = self.behind {
            ui.painter().image(s, 5.0, b, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        // Without a song the numbers are those of 2002, and else the minutes at each quarter.
        let quarter = if now.1 > 0.0 { now.1 / 240.0 } else { 1.0 };
        for (n, x, y, size) in [(1.0, 45.0, 43.0, 32.0), (2.0, 116.0, 28.0, 39.0), (3.0, 194.0, 43.0, 32.0)] {
            let l = ui.layout_text(&format!("{:.1}", quarter * n), &TextStyle::new(size).weight(Weight::Regular));
            ui.painter().text(o + vec2(x, y) - l.size * 0.5, &l, Color::hex(0xE4ECFF).alpha(0.55));
        }
        let l = ui.layout_text(&songs::time(now.0 as u32), &TextStyle::new(15.5).weight(Weight::Regular));
        look::shaded(&mut ui.painter(), &l, o + vec2(127.0, 76.0) - l.size * 0.5, Color::WHITE, &ON_WINDOW);

        let (low, left) = (o.y + 110.0, o.x + 14.0);
        let step = 221.0 / BARS as f32;
        for i in 0..BARS {
            let x = left + i as f32 * step;
            // They fade out at both ends, as the arc does.
            let part = ((i.min(BARS - 1 - i) as f32 + 1.0) / 6.0).min(1.0);
            let (h, peak) = (self.level[i] * 18.0, self.peaks[i] * 18.0);
            let mut p = ui.painter();
            p.fill(rect(x, low - h, step - 1.1, h), 0.0, Color::hex(0xE6EEFF).alpha(0.62 * part));
            p.fill(rect(x - 0.3, low - peak - 2.0, step - 0.5, 1.0), 0.0, Color::white(0.95 * part));
        }
        ui.painter().fill(rect(left, low, 221.0, 0.8), 0.0, Color::white(0.45));

        let error = self.error.clone().or_else(|| self.player.as_ref().and_then(|p| p.error()));
        let text = match (error, self.track()) {
            (Some(e), _) => e,
            (_, Some(t)) if t.title.is_empty() => t.path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            (_, Some(t)) if t.artist.is_empty() => t.title,
            (_, Some(t)) => format!("{} : {}", t.artist, t.title),
            (_, None) if self.starts || self.behind.is_none() => String::new(),
            _ => "There is no music in my Music yet".into(),
        };
        let l = ui.layout_text(&text, &TextStyle::new(10.8).weight(Weight::Bold));
        let (x, room) = (o.x + 12.0, 226.0);
        let y = (o.y + 122.0 - l.size.y / 2.0).round();
        let long = l.size.x > room;
        // A long title stands still for a moment and then runs through.
        let round = l.size.x + 44.0;
        let gone = if long && self.plays() && !shell::still() { ((ui.ctx.time - self.since - 2.0).max(0.0) as f32 * 24.0) % round } else { 0.0 };
        let mut p = ui.painter();
        let shown = Rect { min: vec2(x - 8.0, y - 6.0), max: vec2(x + room + 6.0, y + 24.0) };
        let mask = p.add_mask(shown, 0.0, false, Feather { left: 8.0, right: if long { 26.0 } else { 0.0 }, ..Default::default() });
        p.with_mask(mask, |p| {
            for n in 0..=(gone > 0.0) as usize {
                look::shaded(p, &l, vec2(x - gone + n as f32 * round, y), Color::WHITE, &ON_WINDOW);
            }
        });

        let to = needle(if now.1 > 0.0 { now.0 / now.1 } else { 0.0 });
        let from = o + PIVOT;
        p.line(from + vec2(2.0, 1.5), from + to * NEEDLE + vec2(2.0, 1.5), 1.4, Color::hex(0x001A4D).alpha(0.3));
        p.line(from, from + to * NEEDLE, 1.1, Color::hex(0xF2F6FF));
        p.line(from + to * (NEEDLE - 8.0), from + to * NEEDLE, 1.2, Color::hex(0xF08A4A));
        p.fill(Rect::from_center_size(from, Vec2::splat(9.0)), Corner::Capsule, Color::hex(0xB9CBEA));
        drop(p);
        ui.clip = whole;
    }

    fn knob(&mut self, ui: &mut Ui, c: Vec2) {
        let b = Rect::from_center_size(c, Vec2::splat(54.0));
        let id = Id::new("volume");
        let r = ui.interact(id, b, Sense::Drag);
        ui.ctx.focusable(id);
        if let Some(n) = ui.access(id, Role::Slider, b) {
            n.label(format!("Volume, {} percent", (self.volume * 100.0).round()));
        }
        if let (true, Some(p)) = (r.held, ui.ctx.input.pointer) {
            let now = (p - c).y.atan2((p - c).x);
            if let Some(was) = self.turned.replace(now) {
                use std::f32::consts::{PI, TAU};
                self.turn(((now - was + PI).rem_euclid(TAU) - PI) / TAU);
            }
        } else {
            self.turned = None;
        }
        let wheel = ui.scroll_wheel(id, b, false, true).y;
        self.turn(wheel / 1200.0);
        let level = ui.ctx.animate(id.with("level"), if r.held { 1.0 } else { 0.6 * r.hovered as u8 as f32 }, Tuning::SNAP);
        let top = -std::f32::consts::FRAC_PI_2;
        let sweep = std::f32::consts::TAU * self.volume;
        let mut p = ui.painter();
        if sweep > 0.01 {
            p.arc(c, 23.4, 4.6, top, sweep, Color::white(0.85), Color::hex(0xCFE4FF).alpha(0.6));
        }
        p.fill(Rect::from_center_size(c, Vec2::splat(40.0)), Corner::Capsule, Color::white(0.12 * level));
        let to = vec2((top + sweep).cos(), (top + sweep).sin());
        p.line(c + to * 11.5, c + to * 18.0, 2.0, Color::WHITE);
        drop(p);
        ui.focus_ring(id, b, Corner::Capsule);
    }
}

/// The signs on the buttons, around the middle of each.
fn sign(p: &mut Painter, c: Vec2, label: &str) {
    let ink = Color::hex(0xF4F9FF);
    // A triangle of thin strips, to the right or to the left.
    let mut arrow = |x: f32, half: f32, wide: f32, right: bool| {
        let n = (wide * 4.0) as i32;
        for i in 0..n {
            let t = (i as f32 + 0.5) / n as f32;
            let x = if right { x + t * wide } else { x - t * wide };
            p.fill(Rect::from_center_size(c + vec2(x, 0.0), vec2(wide / n as f32 + 0.15, 2.0 * half * (1.0 - t))), 0.0, ink);
        }
    };
    match label {
        "Play" => arrow(-3.3, 6.2, 9.0, true),
        "Pause" => [-3.2, 3.2].into_iter().for_each(|x| p.fill(Rect::from_center_size(c + vec2(x, 0.0), vec2(3.2, 11.0)), 0.6, ink)),
        "Stop" => p.fill(Rect::from_center_size(c, vec2(6.2, 6.2)), 0.5, ink),
        "Next" => {
            arrow(-2.6, 3.4, 4.4, true);
            p.fill(Rect::from_center_size(c + vec2(2.8, 0.0), vec2(1.3, 6.6)), 0.0, ink);
        }
        _ => {
            arrow(2.6, 3.4, 4.4, false);
            p.fill(Rect::from_center_size(c - vec2(2.8, 0.0), vec2(1.3, 6.6)), 0.0, ink);
        }
    }
}

impl App for Media {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        self.hwnd = window::dress(window, SIZE, false, 0.0).unwrap_or_default();
        // It has one size only.
        window.set_enabled_buttons(WindowButtons::CLOSE | WindowButtons::MINIMIZE);
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.waker = ctx.waker();
        self.art = look::art(ctx, [include_bytes!("../assets/player.png"), PARTS]);
        if self.starts {
            self.play_or_pause();
        }
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(p) = &self.player {
            p.stop();
        }
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        window::moves(ctx, self.hwnd);
        self.hear(ctx);
        let (f, zoomed) = window::place(ctx, self.hwnd);
        let now = self.time(ctx.time);
        for (k, _) in ctx.input.keys.clone() {
            match k {
                Key::Char(' ') => self.play_or_pause(),
                Key::Up => self.turn(0.05),
                Key::Down => self.turn(-0.05),
                Key::Left | Key::Right => {
                    let by = if k == Key::Right { 5.0 } else { -5.0 };
                    self.player.iter().filter(|_| now.1 > 0.0).for_each(|p| p.seek((now.0 + by).clamp(0.0, now.1)));
                }
                _ => {}
            }
        }
        let plays = self.plays();
        let moves = self.follow(now.0, plays, ctx.dt.min(0.1));
        if moves || self.seek.is_some() && self.player.is_some() {
            // As often as the bars change.
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        region(ctx, "player", ctx.screen, |ui| {
            let Some([frame, parts]) = self.art else { return };
            ui.painter().image(Rect::from_min_size(f.min, SIZE), 0.0, frame, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            window::title(ui, parts, self.hwnd, f, zoomed, "Media Player", false);
            let o = f.min + vec2(NEAR, NEAR);
            let s = SCREEN.translate(o);
            // The lower part of the screen has no places of the song.
            let dial = Rect { max: vec2(s.max.x, s.min.y + 88.0), ..s };
            let r = ui.interact(Id::new("where"), dial, Sense::Drag);
            if let Some(n) = ui.access(r.id, Role::Slider, dial) {
                n.label("Position in the song");
            }
            if let (true, true, Some(at), Some(p)) = (r.held, now.1 > 0.0, ui.ctx.input.pointer, &self.player) {
                p.seek(part_at(at - s.min) * now.1);
                ui.ctx.request_repaint();
            }
            self.screen(ui, s, now);
            for (label, x, r) in [(if plays { "Pause" } else { "Play" }, 91.0, 12.2), ("Stop", 117.5, 7.8), ("Previous", 209.7, 7.9), ("Next", 229.0, 7.9)] {
                let b = Rect::from_center_size(o + vec2(x, 204.0), Vec2::splat(2.0 * r));
                let r = look::press(ui, Id::new(("player", x as u32)), label, b);
                let level = ui.ctx.animate(r.id.with("level"), r.hovered as u8 as f32, Tuning::SNAP);
                ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.18) } else { Color::white(0.28 * level) });
                sign(&mut ui.painter(), b.center(), label);
                ui.focus_ring(r.id, b, Corner::Capsule);
                if r.clicked {
                    match label {
                        "Stop" => self.player.iter().for_each(|p| p.rest()),
                        "Previous" => self.step(-1),
                        "Next" => self.step(1),
                        _ => self.play_or_pause(),
                    }
                    ui.ctx.request_repaint();
                }
            }
            self.knob(ui, o + KNOB);
        });
    }
}
