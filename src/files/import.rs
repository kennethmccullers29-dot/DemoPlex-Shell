//! The window "Windows Picture and Video Acquisition" of 2002, inside of the file window: it copies pictures from a
//! camera, a phone or a memory card, grouped into events by their time.

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use super::albums::tick;
use super::edits::{inner_window, tab};
use super::*;
use crate::camera::{self, Shot, Source};

pub struct Event {
    pub name: String,
    pub shots: Vec<Shot>,
    /// Numbers of those that are not copied.
    out: HashSet<usize>,
    scroll: f32,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Step {
    Welcome,
    Looking,
    Events,
    Copying,
    Done,
}

pub struct Import {
    pub step: Step,
    pub sources: Option<Vec<Source>>,
    pub picked: usize,
    pub events: Vec<Event>,
    pub tab: usize,
    found: usize,
    /// How many are on this computer already.
    known: usize,
    /// The number of the event and the picture that is being copied.
    now: (usize, Option<Shot>),
    /// Pictures and bytes: those that are done, and all.
    done: (usize, usize),
    bytes: (u64, u64),
    since: Instant,
    pub failed: Vec<(String, String)>,
    error: String,
    /// Says to a thread that nobody waits for it any more.
    stop: Arc<AtomicBool>,
    closing: bool,
}

impl Drop for Import {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the threads say. Each belongs to the import with the same `stop`.
pub enum Tell {
    Sources(Vec<Source>),
    Folder(PathBuf),
    Found(usize),
    Shots(Result<Vec<Shot>, String>),
    /// This one of this event is next.
    Next(usize, Shot),
    Copied(Shot, Option<String>),
    End,
}

/// The green bar of the original, in small pieces.
fn progress(ui: &mut Ui, r: Rect, part: f32) {
    let mut p = ui.painter();
    p.gradient(r, 6.0, Color::hex(0xEDF2E8), Color::WHITE, vec2(0.0, 1.0));
    p.stroke(r.shrink(0.5), 6.0, 1.0, Color::hex(0x8FB98A));
    let n = ((r.width() - 12.0) / 8.0).floor();
    for i in 0..(n * part.clamp(0.0, 1.0)).round() as usize {
        let t = i as f32 / n;
        p.fill(rect(r.min.x + 6.0 + 8.0 * i as f32, r.min.y + 4.0, 6.0, r.height() - 8.0), 0.0, Color::rgb(0.66 - 0.6 * t, 0.80 - 0.35 * t, 0.58 - 0.5 * t));
    }
}

fn pictures(n: usize) -> String {
    format!("{n} {}", if n == 1 { "picture" } else { "pictures" })
}

impl Files {
    pub(super) fn start_import(&mut self) {
        self.keep_note();
        self.pics.import = Some(Import {
            step: Step::Welcome,
            sources: None,
            picked: 0,
            events: Vec::new(),
            tab: 0,
            found: 0,
            known: 0,
            now: (0, None),
            done: (0, 0),
            bytes: (0, 0),
            since: Instant::now(),
            failed: Vec::new(),
            error: String::new(),
            stop: Default::default(),
            closing: false,
        });
        self.ask_sources();
    }

    /// Runs `f` on a thread of its own, with something to tell this window how it goes.
    fn import_thread(&self, f: impl FnOnce(&AtomicBool, &dyn Fn(Tell)) + Send + 'static) {
        let Some(i) = &self.pics.import else { return };
        let (stop, to, waker) = (i.stop.clone(), self.news.0.clone(), self.waker.clone());
        shell::aside(move || {
            f(&stop, &|t| {
                let _ = to.send(News::Import(stop.clone(), t));
                if let Some(w) = &waker {
                    w.wake();
                }
            });
        });
    }

    fn ask_sources(&self) {
        self.import_thread(|_, tell| tell(Tell::Sources(camera::sources())));
    }

    pub(super) fn take_import(&mut self, of: Arc<AtomicBool>, tell: Tell) {
        let Some(i) = self.pics.import.as_mut().filter(|i| Arc::ptr_eq(&i.stop, &of)) else { return };
        match tell {
            Tell::Sources(all) => {
                // Folders that the user picked stay.
                let own = i.sources.take().into_iter().flatten().filter(|s| s.name.starts_with("Folder ") && !all.contains(s));
                i.sources = Some(all.iter().cloned().chain(own).collect());
                i.picked = i.picked.min(i.sources.as_ref().map_or(0, |s| s.len().saturating_sub(1)));
            }
            Tell::Folder(at) => {
                let all = i.sources.get_or_insert_default();
                all.push(Source { name: format!("Folder \u{201c}{}\u{201d}", at.file_name().unwrap_or(at.as_os_str()).to_string_lossy()), at });
                i.picked = all.len() - 1;
            }
            Tell::Found(n) => i.found = n,
            Tell::Shots(Err(why)) => (i.step, i.error) = (Step::Welcome, format!("This can\u{2019}t be read: {why}")),
            Tell::Shots(Ok(mut all)) => {
                let here: HashSet<(String, u64)> = self.entries.iter().map(|e| (e.name.to_lowercase(), e.size)).collect();
                let n = all.len();
                all.retain(|s| s.size == 0 || !here.contains(&(s.name.to_lowercase(), s.size)));
                i.known = n - all.len();
                if all.is_empty() {
                    i.step = Step::Welcome;
                    i.error = if n == 0 {
                        "No pictures were found there. A phone has to be unlocked, and has to allow it.".into()
                    } else {
                        "All pictures from there are on this computer already.".into()
                    };
                    return;
                }
                let events = camera::events(all);
                let names = camera::names(&events);
                i.events = names.into_iter().zip(events).map(|(name, shots)| Event { name, shots, out: HashSet::new(), scroll: 0.0 }).collect();
                // The newest is the one that the user has in mind.
                (i.step, i.tab) = (Step::Events, i.events.len() - 1);
            }
            Tell::Next(event, shot) => i.now = (event, Some(shot)),
            Tell::Copied(shot, error) => {
                i.done.0 += 1;
                i.bytes.0 += shot.size;
                i.failed.extend(error.map(|e| (shot.name, e)));
            }
            Tell::End => i.step = Step::Done,
        }
    }

    pub(super) fn look_for_shots(&mut self) {
        let Some(i) = &mut self.pics.import else { return };
        let Some(at) = i.sources.as_ref().and_then(|s| s.get(i.picked)).map(|s| s.at.clone()) else { return };
        (i.step, i.found) = (Step::Looking, 0);
        i.error.clear();
        self.import_thread(move |stop, tell| {
            let mut told = Instant::now();
            let all = camera::look(&at, stop, |n| {
                if told.elapsed().as_millis() > 100 {
                    tell(Tell::Found(n));
                    told = Instant::now();
                }
            });
            tell(Tell::Shots(all));
        });
    }

    pub(super) fn copy_shots(&mut self) {
        let Some(root) = self.known("my Pictures").cloned() else { return };
        let Some(i) = &mut self.pics.import else { return };
        let mut all = Vec::new();
        for (n, e) in i.events.iter_mut().enumerate() {
            e.name = e.name.trim().trim_end_matches('.').into();
            let shots: Vec<Shot> = e.shots.iter().enumerate().filter(|s| !e.out.contains(&s.0)).map(|s| s.1.clone()).collect();
            if !shots.is_empty() && !shelf::allowed(&e.name) {
                (i.tab, i.error) = (n, if e.name.is_empty() { "This event needs a name.".into() } else { "A name can\u{2019}t have any of these: \\ / : * ? \" < > |".into() });
                return;
            }
            let folder = root.join(&e.name);
            all.extend(shots.into_iter().map(|s| (n, s, folder.clone())));
        }
        if all.is_empty() {
            i.error = "Choose at least one picture.".into();
            return;
        }
        (i.step, i.since, i.done, i.bytes) = (Step::Copying, Instant::now(), (0, all.len()), (0, all.iter().map(|a| a.1.size).sum()));
        i.error.clear();
        self.import_thread(move |stop, tell| {
            for (n, shot, folder) in all {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                tell(Tell::Next(n, shot.clone()));
                let error = camera::copy(&shot, &folder).err();
                tell(Tell::Copied(shot, error));
            }
            tell(Tell::End);
        });
    }

    pub(super) fn import_window(&mut self, ctx: &mut Context, f: Rect) {
        let open = self.pics.import.as_ref().is_some_and(|i| !i.closing);
        let come = self.level(ctx, Id::new("import window"), open as u8 as f32).min(1.0);
        let Some(mut i) = self.pics.import.take() else { return };
        if !open && come < 0.02 {
            return;
        }
        let (mut ui, b, mut cancel) = inner_window(ctx, f, "import pictures", "Windows Picture and Video Acquisition", vec2(740.0, 510.0), come, open, Color::hex(0x5B73B3));
        #[cfg(test)]
        {
            self.pics.at = Some(b);
        }
        let ui = &mut ui;
        let (whole, first) = (ui.clip, i.step == Step::Welcome);
        let page = Rect { min: b.min + vec2(1.0, 30.0), max: b.max - vec2(1.0, 46.0) };
        ui.clip = page.intersect(whole);
        // The sweep and the frame, which are large on the first page only.
        let s = if first { 1.0 } else { 0.42 };
        self.album_part(ui, rect(0.0, 206.5, 604.0, 102.0), Rect { min: page.min + vec2(40.0, 0.0), max: page.min + vec2(if first { 620.0 } else { 560.0 }, if first { 200.0 } else { 78.0 }) });
        let wide = b.width() > 560.0;
        if wide || !first {
            self.album_part(ui, rect(0.0, 0.0, 183.0, 192.0), Rect::from_min_size(page.min + if first { vec2(26.0, 12.0) } else { vec2(16.0, -2.0) }, vec2(183.0, 192.0) * s));
        }
        let blue = Color::hex(0x2163BC);
        let x = if first { page.min.x + if wide { 246.0 } else { 26.0 } } else { page.min.x + 108.0 };
        let room = page.max.x - x - 24.0;
        let said = |ui: &mut Ui, text: &str, y: f32| {
            let l = ui.layout_text(text, &TextStyle::new(11.2).weight(Weight::Medium).wrap(room));
            ui.painter().text(vec2(x, y), &l, Color::hex(0x2A5C9E));
            y + l.size.y
        };
        let (title, below) = match i.step {
            Step::Welcome => ("Pictures and Video Acquisition", String::new()),
            Step::Looking => ("Looking for pictures", "Please wait. A phone with many pictures can take a few minutes.".into()),
            Step::Events => ("Please name these events", format!("Your pictures and videos are grouped into events based on time.{}", if i.known > 0 { format!(" {} on this computer already.", if i.known == 1 { "1 is".into() } else { format!("{} are", i.known) }) } else { String::new() })),
            Step::Copying => ("Capture in Progress", "Please wait while the pictures and videos are being copied to your computer.".into()),
            Step::Done => ("Transfer Complete", String::new()),
        };
        if first {
            look::line(ui, "Welcome", 15.0, Weight::Regular, blue, x + 4.0, page.min.y + 34.0);
            let l = look::fit(ui, title, &TextStyle::new(26.0), room);
            ui.painter().text(vec2(x + 10.0, page.min.y + 42.0), &l, blue);
        } else {
            look::line(ui, title, 16.5, Weight::Regular, blue, x, page.min.y + 22.0);
            let l = look::fit(ui, &below, &TextStyle::new(11.0).weight(Weight::Medium), room);
            ui.painter().text(vec2(x + 6.0, page.min.y + 38.0), &l, GREY);
        }
        // What the buttons are called on this page, and whether the first one can be used.
        let mut next = None;
        match i.step {
            Step::Welcome => {
                let mut y = said(ui, "This copies pictures and videos from a camera, a phone or a memory card to my Pictures. Nothing on the device is changed or deleted.", page.min.y + 104.0) + 24.0;
                look::line(ui, "Copy from:", 11.2, Weight::Regular, GREY, x, y);
                y += 24.0;
                let sources = i.sources.clone();
                for (n, s) in sources.iter().flatten().enumerate().take(5) {
                    let r = look::press(ui, Id::new(("source", n)), &s.name, rect(x, y - 11.0, room, 22.0));
                    let c = Rect::from_center_size(vec2(x + 10.0, y), Vec2::splat(13.0));
                    let mut p = ui.painter();
                    p.gradient(c, Corner::Capsule, Color::WHITE, Color::hex(0xCFE0F5), vec2(0.0, 1.0));
                    p.stroke(c, Corner::Capsule, 1.0, Color::hex(0x4A7FC4));
                    if n == i.picked {
                        p.fill(c.shrink(3.0), Corner::Capsule, Color::hex(0x2A6FD0));
                    }
                    drop(p);
                    let l = look::fit(ui, &s.name, &TextStyle::new(11.6), room - 30.0);
                    ui.painter().text(vec2(x + 26.0, (y - l.size.y / 2.0).round()), &l, if r.hovered || n == i.picked { DEEP } else { GREY });
                    ui.focus_ring(r.id, r.rect, 3.0);
                    if r.clicked {
                        i.picked = n;
                    }
                    y += 23.0;
                }
                match &sources {
                    None => _ = look::line(ui, "Looking for devices\u{2026}", 11.2, Weight::Regular, GREY, x + 4.0, y),
                    Some(s) if s.is_empty() => {
                        said(ui, "No camera, phone or memory card was found. Connect it, and unlock a phone and let it share its pictures.", y - 8.0);
                        y += 20.0;
                    }
                    _ => {}
                }
                y += 24.0;
                if link(ui, Id::new("look again"), "Look ", "again", x + 2.0, y, false).0 {
                    i.error.clear();
                    self.pics.import = Some(i);
                    self.ask_sources();
                    ui.ctx.request_repaint();
                    ui.clip = whole;
                    return;
                }
                if link(ui, Id::new("from folder"), "Choose ", "a folder\u{2026}", x + 90.0, y, false).0 {
                    self.pics.import = Some(i);
                    let h = self.hwnd;
                    self.import_thread(move |_, tell| {
                        if let Some(f) = shell::pick_folder(h) {
                            tell(Tell::Folder(f));
                        }
                    });
                    ui.clip = whole;
                    return;
                }
                next = Some(("Next", sources.is_some_and(|s| !s.is_empty())));
            }
            Step::Looking => {
                look::line(ui, &format!("{} found so far", pictures(i.found)), 12.0, Weight::Regular, DEEP, x, page.min.y + 120.0);
                // It isn't known how many there are, so the bar only shows that something happens.
                let t = (ui.ctx.time / 2.0).fract() as f32;
                progress(ui, rect(x, page.min.y + 136.0, 240.0, 16.0), t);
                ui.ctx.request_repaint();
            }
            Step::Events => {
                self.events_page(ui, &mut i, page);
                next = Some(("Copy", true));
            }
            Step::Copying | Step::Done => {
                let frame = Rect { min: page.min + vec2(56.0, 84.0), max: page.max - vec2(24.0, 22.0) };
                ui.painter().gradient(frame, 6.0, Color::white(0.9), Color::white(0.4), vec2(0.0, 1.0));
                ui.painter().stroke(frame.shrink(0.5), 6.0, 1.0, LIGHT.alpha(0.6));
                let (x, mut y) = (frame.min.x + 18.0, frame.min.y + 24.0);
                let half = (frame.width() * 0.46).max(220.0);
                let good = i.done.0 - i.failed.len();
                if i.step == Step::Done {
                    let n = i.events.iter().filter(|e| e.out.len() < e.shots.len()).count();
                    look::line(ui, &format!("{} in {n} {} copied to my Pictures.", pictures(good), if n == 1 { "event" } else { "events" }), 13.0, Weight::Medium, DEEP, x, y);
                    y += 28.0;
                    look::line(ui, "They are still on the device, too.", 11.2, Weight::Regular, GREY, x, y);
                    y += 30.0;
                    if !i.failed.is_empty() {
                        look::line(ui, &format!("{} could not be copied:", pictures(i.failed.len())), 11.4, Weight::Medium, Color::hex(0xB03A2E), x, y);
                        y += 20.0;
                        for (name, why) in i.failed.iter().take(((frame.max.y - y) / 18.0).max(0.0) as usize) {
                            let l = look::fit(ui, &format!("{name}: {why}"), &TextStyle::new(10.8), frame.width() - 36.0);
                            ui.painter().text(vec2(x, y - 6.0), &l, GREY);
                            y += 18.0;
                        }
                    }
                    next = Some(("Show them", good > 0));
                } else if let (n, Some(shot)) = i.now.clone() {
                    let name = i.events[n].name.clone();
                    let left = if i.bytes.1 > 0 { i.bytes.0 as f32 / i.bytes.1 as f32 } else { i.done.0 as f32 / i.done.1 as f32 };
                    let spent = i.since.elapsed().as_secs_f32();
                    let rest = (left > 0.02 && spent > 2.0).then(|| spent / left * (1.0 - left));
                    let time = match rest {
                        None => "Time remaining: \u{2026}".into(),
                        Some(s) if s < 60.0 => "Time remaining: less than a minute".into(),
                        Some(s) => format!("Time remaining: about {} minutes", (s / 60.0).ceil()),
                    };
                    let lines = [
                        ("Currently copying\u{2026}".to_string(), Weight::Medium),
                        (format!("Location: my Pictures / {name}"), Weight::Regular),
                        (format!("Title: {}", shot.name), Weight::Regular),
                        (format!("Copying {} of {}", (i.done.0 + 1).min(i.done.1), i.done.1), Weight::Regular),
                    ];
                    for (text, weight) in lines {
                        let l = look::fit(ui, &text, &TextStyle::new(11.2).weight(weight), half - 24.0);
                        ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, GREY);
                        y += 23.0;
                    }
                    progress(ui, rect(x + 6.0, y - 4.0, 190.0, 16.0), left);
                    look::line(ui, &time, 11.2, Weight::Regular, GREY, x, y + 30.0);
                    let to = Rect { min: vec2(frame.min.x + half + 8.0, frame.min.y + 12.0), max: frame.max - vec2(12.0, 12.0) };
                    if to.width() > 60.0 {
                        self.small(ui, &shot.at, 0, to);
                    }
                }
            }
        }
        ui.clip = whole;
        let y = b.max.y - 35.0;
        if !i.error.is_empty() {
            let l = look::fit(ui, &i.error, &TextStyle::new(11.0).weight(Weight::Medium), b.width() - 260.0);
            ui.painter().text(vec2(b.min.x + 18.0, (y + 12.0 - l.size.y / 2.0).round()), &l, Color::hex(0xFFE9A8));
        }
        let mut go = false;
        if let Some((label, can)) = next {
            let opacity = ui.opacity;
            ui.opacity *= if can { 1.0 } else { 0.5 };
            go = look::button(ui, "import next", label, rect(b.max.x - 228.0, y, 100.0, 24.0)) && can;
            ui.opacity = opacity;
        }
        cancel |= look::button(ui, "import cancel", if i.step == Step::Done { "Close" } else { "Cancel" }, rect(b.max.x - 118.0, y, 100.0, 24.0));
        let step = i.step;
        if cancel || (go && step == Step::Done) {
            i.stop.store(true, Ordering::Relaxed);
            i.closing = true;
            ui.ctx.set_focus(None);
        }
        if go || cancel {
            ui.ctx.request_repaint();
        }
        self.pics.import = Some(i);
        match step {
            Step::Welcome if go => self.look_for_shots(),
            Step::Events if go => self.copy_shots(),
            Step::Done if go => {
                self.go(Place::Pictures);
            }
            _ => {}
        }
    }

    /// The events behind their tabs, each with a name and its pictures.
    fn events_page(&mut self, ui: &mut Ui, i: &mut Import, page: Rect) {
        let b = Rect { min: page.min + vec2(40.0, 106.0), max: page.max - vec2(24.0, 14.0) };
        let mut p = ui.painter();
        p.gradient(b, 5.0, Color::white(0.95), Color::white(0.45), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 5.0, 1.0, LIGHT.alpha(0.7));
        drop(p);
        // As many tabs as there is room for, among them the open one.
        let fit = ((b.width() - 60.0) / 92.0).floor().max(1.0) as usize;
        let start = i.tab.saturating_sub(fit / 2).min(i.events.len().saturating_sub(fit));
        let mut x = b.min.x + 2.0;
        for n in start..(start + fit).min(i.events.len()) {
            let (clicked, wide) = tab(ui, Id::new(("event", n)), &format!("Event {}", n + 1), x, b.min.y + 1.0, n == i.tab);
            if clicked {
                i.tab = n;
                i.error.clear();
            }
            x += wide;
        }
        if i.events.len() > fit {
            for (label, at, by) in [("Event before", b.max.x - 36.0, -1), ("Next event", b.max.x - 14.0, 1)] {
                let c = vec2(at, b.min.y - 9.0);
                let r = look::press(ui, Id::new(label), label, Rect::from_center_size(c, Vec2::splat(18.0)));
                pictures::arrow(ui, c, by < 0, if r.hovered { DEEP } else { LIGHT });
                ui.focus_ring(r.id, r.rect, 3.0);
                if r.clicked {
                    i.tab = i.tab.saturating_add_signed(by).min(i.events.len() - 1);
                }
            }
        }
        let e = &mut i.events[i.tab];
        look::line(ui, "Name:", 11.6, Weight::Medium, DEEP, b.min.x + 18.0, b.min.y + 24.0);
        let r = self.field(ui, b.min.x + 62.0, b.min.y + 15.0, (b.width() - 300.0).clamp(120.0, 280.0));
        let before = e.name.clone();
        self.edit(ui, "event name", &mut e.name, "", r, 10.8, 0);
        if e.name != before {
            i.error.clear();
        }
        let count = format!("{} of {}, {}", e.shots.len() - e.out.len(), pictures(e.shots.len()), when(e.shots[0].taken));
        let l = look::fit(ui, &count, &TextStyle::new(10.8), b.max.x - r.max.x - 30.0);
        ui.painter().text(vec2(r.max.x + 20.0, (b.min.y + 24.0 - l.size.y / 2.0).round()), &l, GREY);
        look::line(ui, "Click a picture that you don\u{2019}t want to copy.", 10.8, Weight::Regular, Color::hex(0x2E6DB4), b.min.x + 18.0, b.min.y + 48.0);

        let list = Rect { min: b.min + vec2(12.0, 62.0), max: b.max - vec2(12.0, 6.0) };
        let pitch = vec2(82.0, 66.0);
        let columns = ((list.width() - 14.0) / pitch.x).floor().max(1.0) as usize;
        let high = e.shots.len().div_ceil(columns) as f32 * pitch.y;
        let most = (high - list.height()).max(0.0);
        let whole = ui.clip;
        ui.clip = list.intersect(whole);
        for n in 0..e.shots.len() {
            let at = list.min + vec2((n % columns) as f32 * pitch.x, (n / columns) as f32 * pitch.y - e.scroll);
            let c = Rect::from_min_size(at, pitch - vec2(4.0, 4.0));
            if !c.intersects(&list) {
                continue;
            }
            let s = e.shots[n].clone();
            let r = look::press(ui, Id::new(("shot", i.tab, n)), &s.name, c);
            let on = !e.out.contains(&n);
            let opacity = ui.opacity;
            ui.opacity *= if on { 1.0 } else { 0.35 };
            let drawn = self.small(ui, &s.at, 0, c.shrink(6.0));
            if let (Some(d), Kind::Video) = (drawn, Kind::of(&s.name)) {
                pictures::film(ui, d);
            }
            ui.opacity = opacity;
            tick(ui, Rect::from_min_size(drawn.map_or(c.min + Vec2::splat(6.0), |d| d.min), Vec2::splat(13.0)), on, r.hovered);
            ui.focus_ring(r.id, c, 3.0);
            if r.clicked && !e.out.remove(&n) {
                e.out.insert(n);
            }
        }
        ui.clip = whole;
        if let Some(a) = self.art.filter(|_| most > 0.0) {
            window::bar(ui, a[4], 7, list.max.x - 8.0, list, (list.min.y + 4.0, list.max.y - 4.0), high, &mut e.scroll);
        }
    }
}
