//! The page "my Programs" of the file window, after "my Programs & Services" of the original demo: all programs by
//! category, and one of the categories or a search as tiles. The control panel has the same look.

use super::*;
use crate::apps::{KINDS, Program};

/// The picture `files-programs.png`: tiles of glass, the last one empty, then icons for tasks and the two banners.
pub const SHEET: Vec2 = vec2(560.0, 526.0);
const GLASS: Vec2 = vec2(90.0, 104.0);
const EMPTY: usize = 7;
const BOX: Rect = Rect { min: vec2(220.0, 106.0), max: vec2(386.0, 307.0) };
const ORANGE: Color = Color::hex(0xDE8A00);
const HEAD: Color = Color::hex(0x1163BC);
/// How high a tile with a program is, with the room below it.
const CARD: f32 = 84.0;
/// Pages that are not higher than this have no banner.
pub(super) const SMALL: f32 = 260.0;

#[derive(Default)]
pub struct Programs {
    pub all: Vec<Program>,
    /// All of them as tiles, and not three of each category.
    pub tiles: bool,
    /// Those that are used most come first.
    pub often: bool,
}

#[derive(Clone, Debug)]
pub enum Do {
    Tiles(bool),
    Often(bool),
    /// Pins it to Start, or takes it off.
    Pin(String),
}

/// A category on a tile of glass: its picture, or else what the icon on an empty one is of.
pub(super) struct Shelf {
    pub(super) title: String,
    pub(super) art: Result<usize, Option<PathBuf>>,
    pub(super) words: Vec<(String, Act)>,
    pub(super) act: Option<Act>,
}

/// The programs that the filter lets through, by category.
pub fn groups(all: &[Program], only: Option<usize>, filter: &Filter, often: bool) -> Vec<(usize, Vec<usize>)> {
    let text = filter.text.trim().to_lowercase();
    let fits = |p: &Program| {
        let first = p.app.name.chars().next().map_or(' ', |c| c.to_ascii_uppercase());
        p.app.name.to_lowercase().contains(&text) && filter.letters.is_none_or(|(a, z)| (a..=z).contains(&first))
    };
    let mut found: Vec<(usize, Vec<usize>)> = (0..KINDS.len())
        .filter(|k| only.is_none_or(|o| o == *k))
        .map(|k| (k, (0..all.len()).filter(|&i| all[i].kind == k && fits(&all[i])).collect()))
        .collect();
    found.retain(|g| !g.1.is_empty());
    if often {
        found.iter_mut().for_each(|g| g.1.sort_by_key(|&i| std::cmp::Reverse(all[i].uses)));
    }
    found
}

impl Files {
    pub(super) fn start_programs(&mut self) {
        self.read_aside(|| News::Apps(apps::programs()));
    }

    /// Asks Windows for something that takes a while.
    pub(super) fn read_aside(&self, what: impl FnOnce() -> News + Send + 'static) {
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        shell::aside(move || {
            let _ = to.send(what());
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    pub(super) fn programs_act(&mut self, what: Do) {
        match what {
            Do::Tiles(on) => (self.progs.tiles, self.scroll) = (on, 0.0),
            Do::Often(on) => self.progs.often = on,
            Do::Pin(name) => {
                if let Err(e) = pins::edit(|p| p.toggle_app(&name)) {
                    eprintln!("can't write the pins: {e}");
                }
            }
        }
    }

    pub(super) fn sheet_part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[11], SHEET, from, to);
        }
    }

    /// Words that light up, in one line.
    pub(super) fn lit(&self, ui: &mut Ui, id: Id, words: &str, style: &TextStyle, color: Color, at: Vec2, room: f32) -> bool {
        let l = look::fit(ui, words, style, room);
        let b = rect(at.x - 2.0, at.y - 8.0, l.size.x + 4.0, 16.0);
        let r = look::press(ui, id, words, b);
        ui.painter().text(vec2(at.x, (at.y - l.size.y / 2.0).round()), &l, color);
        if r.hovered {
            ui.painter().fill(rect(at.x, at.y + 7.0, l.size.x, 1.0), 0.0, color.alpha(0.6));
        }
        ui.focus_ring(r.id, b, 3.0);
        r.clicked
    }

    /// Tasks at the left. The first ones have an icon.
    pub(super) fn list_of_tasks(&self, ui: &mut Ui, x: f32, mut y: f32, tasks: Vec<(&str, Act)>, acts: &mut Vec<Act>) -> f32 {
        for (n, (words, act)) in tasks.into_iter().enumerate() {
            if n < 3 {
                self.sheet_part(ui, rect(190.0, 106.0 + 22.0 * n as f32, 24.0, 22.0), rect(x - 3.0, y - 11.0, 24.0, 22.0));
            }
            if self.lit(ui, Id::new(("page task", words)), words, &TextStyle::new(10.8), GREY, vec2(x + 22.0, y), 124.0) {
                acts.push(act);
            }
            y += 21.0;
        }
        y
    }

    /// The field that narrows down what a page shows. Returns where it ends.
    pub(super) fn narrow(&mut self, ui: &mut Ui, x: f32, y: f32, acts: &mut Vec<Act>) -> f32 {
        look::line(ui, "Name:", 10.8, Weight::Regular, GREY, x + 4.0, y);
        let r = self.field(ui, x, y + 10.0, 130.0);
        let mut text = self.filter.text.clone();
        self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
        if text != self.filter.text {
            acts.push(Act::Filter(Filter { text, ..self.filter.clone() }));
        }
        y + 45.0
    }

    pub(super) fn left_of_programs(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        let open = |what: &str| Act::Start(what.into());
        if let Some(f) = self.unfold(ui, "program ", "tasks", 14.5, x, &mut y) {
            let tasks = vec![
                ("Default programs", open("ms-settings:defaultapps")),
                ("Add new programs", open("ms-windows-store:")),
                ("Remove a program", open("ms-settings:appsfeatures")),
                ("Search for updates", open("ms-settings:windowsupdate")),
                ("Windows components", open("ms-settings:optionalfeatures")),
                ("Add to favorites", Act::Favorite),
            ];
            y = self.list_of_tasks(ui, x, y + 23.0, tasks, acts);
            self.folded(ui, f, &mut y);
        }
        y += 12.0;
        if let Some(f) = self.unfold(ui, "find ", "programs", 14.5, x, &mut y) {
            y = self.narrow(ui, x, y + 23.0, acts);
            look::line(ui, "Starting with:", 10.8, Weight::Regular, GREY, x + 4.0, y);
            let filter = self.filter.clone();
            acts.extend(letters(ui, x + 4.0, y + 17.0, filter.letters).map(|l| Act::Filter(Filter { letters: l, ..filter.clone() })));
            y += 42.0;
            if filter != Filter::default() {
                if link(ui, Id::new("everything"), "show ", "everything", x + 4.0, y, false).0 {
                    acts.push(Act::Filter(Filter::default()));
                }
                y += 24.0;
            }
            self.folded(ui, f, &mut y);
        }
        y
    }

    /// Categories on glass, as many beside each other as there is room for. Returns how high they are.
    pub(super) fn shelves(&mut self, ui: &mut Ui, at: Vec2, wide: f32, area: Rect, all: Vec<Shelf>, acts: &mut Vec<Act>) -> f32 {
        let columns = (wide / 224.0).floor().max(1.0) as usize;
        let pitch = vec2((wide / columns as f32).floor(), 112.0);
        let rows = all.len().div_ceil(columns);
        for (n, s) in all.into_iter().enumerate() {
            let c = at + vec2((n % columns) as f32 * pitch.x, (n / columns) as f32 * pitch.y);
            if !Rect::from_min_size(c, pitch).intersects(&area) {
                continue;
            }
            let glass = Rect::from_min_size(c, GLASS);
            let k = s.art.as_ref().map_or(EMPTY, |k| *k);
            self.sheet_part(ui, rect((k % 6) as f32 * 92.0, (k / 6) as f32 * 106.0, GLASS.x, GLASS.y), glass);
            if let Err(Some(icon)) = &s.art {
                self.small(ui, icon, 0, Rect::from_center_size(c + vec2(51.0, 33.0), Vec2::splat(32.0)));
            }
            let (x, room) = (c.x + 97.0, pitch.x - 103.0);
            let head = TextStyle::new(12.0).weight(Weight::Semibold);
            match &s.act {
                Some(act) => {
                    let r = look::press(ui, Id::new(("glass", &s.title)), &s.title, rect(c.x + 16.0, c.y, 68.0, 66.0));
                    ui.focus_ring(r.id, r.rect, 5.0);
                    if self.lit(ui, Id::new(("shelf", &s.title)), &s.title, &head, HEAD, vec2(x, c.y + 9.0), room) || r.clicked {
                        acts.push(act.clone());
                    }
                }
                None => {
                    let l = look::fit(ui, &s.title, &head, room);
                    ui.painter().text(vec2(x, (c.y + 9.0 - l.size.y / 2.0).round()), &l, HEAD);
                }
            }
            for (n, (words, act)) in s.words.into_iter().enumerate() {
                let id = Id::new(("shelf word", &s.title, n));
                if self.lit(ui, id, &words, &TextStyle::new(10.6), GREY, vec2(x + 2.0, c.y + 26.0 + 16.5 * n as f32), room) {
                    acts.push(act);
                }
            }
        }
        rows as f32 * pitch.y
    }

    /// The large box below the banner.
    pub(super) fn tray(&self, ui: &mut Ui, area: Rect) {
        let mut p = ui.painter();
        p.gradient(area, 6.0, Color::hex(0xDFE9F6).alpha(0.75), Color::hex(0xC3D6EC).alpha(0.55), vec2(0.0, 1.0));
        p.stroke(area.shrink(0.5), 6.0, 1.0, Color::hex(0x8DB6E8).alpha(0.8));
    }

    fn banner_of_programs(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) {
        let s = (area.height() / BOX.height()).min(1.0);
        self.sheet_part(ui, BOX, Rect::from_min_size(area.min + vec2(4.0, 6.0), BOX.size() * s));
        let (x, y) = (area.min.x + BOX.width() * s + 16.0, area.min.y);
        let size = ((area.max.x - x) / 13.0).min(24.0);
        two(ui, "my ", "Programs & Services", size, x, y + 28.0);
        let n = self.progs.all.len();
        if n == 0 {
            look::line(ui, "Reading the list of Windows\u{2026}", 10.8, Weight::Regular, GREY, x, y + 58.0);
            return;
        }
        let w = look::line(ui, "Programs installed: ", 10.8, Weight::Regular, GREY, x, y + 58.0);
        look::line(ui, &n.to_string(), 10.8, Weight::Bold, HEAD, x + w, y + 58.0);
        let mut often: Vec<usize> = (0..n).filter(|&i| self.progs.all[i].uses > 0).collect();
        often.sort_by_key(|&i| std::cmp::Reverse(self.progs.all[i].uses));
        let two_columns = area.max.x - x > 390.0;
        let room = if two_columns { 185.0 } else { area.max.x - x - 30.0 };
        for (n, i) in often.into_iter().take(((area.height() - 86.0) / 23.0).clamp(0.0, 4.0) as usize).enumerate() {
            let y = y + 105.0 + 23.0 * n as f32;
            if n == 0 {
                look::line(ui, "Used most:", 12.0, Weight::Medium, LIGHT, x, y - 23.0);
            }
            let app = self.progs.all[i].app.clone();
            let id = format!("shell:AppsFolder\\{}", app.id);
            self.small(ui, Path::new(&id), 0, rect(x, y - 9.0, 18.0, 18.0));
            if self.lit(ui, Id::new(("often", n)), &app.name, &TextStyle::new(10.8), GREY, vec2(x + 25.0, y), room - 25.0) {
                acts.push(Act::Start(id));
            }
        }
        if two_columns {
            let x = x + 205.0;
            if self.lit(ui, Id::new("store"), "Microsoft Store", &TextStyle::new(11.0).weight(Weight::Semibold), HEAD, vec2(x, y + 58.0), 180.0) {
                acts.push(Act::Start("ms-windows-store:".into()));
            }
            let l = ui.layout_text("Look for new programs and games, and get updates for the ones you have.", &TextStyle::new(10.6).wrap((area.max.x - x - 8.0).min(210.0)));
            ui.painter().text(vec2(x, y + 69.0), &l, GREY);
        }
    }

    pub(super) fn programs_page(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        let Place::Programs(only) = self.place else { return };
        let filtered = !self.filter.text.trim().is_empty() || self.filter.letters.is_some();
        let tiles = self.progs.tiles || only.is_some() || filtered;
        // The dots by which the window is sized are beside it.
        let mut list = Rect { max: area.max - vec2(7.0, 6.0), ..area };
        // In a small window, the list needs all the room.
        if only.is_none() && !filtered && area.height() > SMALL {
            let high = (area.height() * 0.34).clamp(110.0, BOX.height()).round();
            self.banner_of_programs(ui, rect(area.min.x, area.min.y, area.width(), high), acts);
            list.min.y += high;
        }
        let y = list.min.y + 14.0;
        let word = |t: bool| if t { "as tiles" } else { "by category" };
        if only.is_none()
            && !filtered
            && let Some(at) = self.choice(ui, area.min.x + 7.0, y, "View", word(tiles))
        {
            acts.push(Act::Menu(at, [false, true].map(|t| Item { on: t == tiles, ..item(word(t), Act::Programs(Do::Tiles(t))) }).into()));
        }
        let often = self.progs.often;
        let word = |o: bool| if o { "by most used" } else { "alphabetically" };
        let x = if only.is_none() && !filtered { 130.0 } else { 7.0 };
        if let Some(at) = self.choice(ui, area.min.x + x, y, "Arrange", word(often)) {
            acts.push(Act::Menu(at, [false, true].map(|o| Item { on: o == often, ..item(word(o), Act::Programs(Do::Often(o))) }).into()));
        }
        list.min.y += 28.0;

        let groups = groups(&self.progs.all, only, &self.filter, often);
        if !self.progs.all.is_empty() {
            self.scroll = self.return_to.take().unwrap_or(self.scroll);
        }
        let whole = ui.clip;
        let top = list.min.y - self.scroll;
        let mut high = 0.0;
        if groups.is_empty() {
            if !self.progs.all.is_empty() {
                look::line(ui, "There is no program like this.", 10.8, Weight::Regular, GREY, list.min.x + 8.0, list.min.y + 14.0);
            }
        } else if tiles {
            ui.clip = list;
            let wide = list.width() - 4.0;
            let columns = ((wide - 8.0) / 186.0).floor().max(1.0) as usize;
            let pitch = ((wide - 8.0) / columns as f32).floor();
            for (kind, all) in groups {
                let b = rect(list.min.x, top + high, wide, 32.0 + all.len().div_ceil(columns) as f32 * CARD);
                high += b.height() + 9.0;
                if !b.intersects(&list) {
                    continue;
                }
                self.tray(ui, b);
                let w = look::line(ui, KINDS[kind], 11.6, Weight::Regular, LIGHT, b.min.x + 11.0, b.min.y + 16.0);
                look::line(ui, &all.len().to_string(), 9.8, Weight::Regular, GREY, b.min.x + 19.0 + w, b.min.y + 16.5);
                for (n, i) in all.into_iter().enumerate() {
                    let card = rect(b.min.x + 6.0 + (n % columns) as f32 * pitch, b.min.y + 29.0 + (n / columns) as f32 * CARD, pitch - 6.0, CARD - 7.0);
                    if card.intersects(&list) {
                        self.card(ui, card, i, acts);
                    }
                }
            }
        } else {
            self.tray(ui, list);
            ui.clip = list.shrink(1.0);
            let all = groups
                .into_iter()
                .map(|(kind, all)| {
                    let start = |i: &usize| (self.progs.all[*i].app.name.clone(), Act::Start(format!("shell:AppsFolder\\{}", self.progs.all[*i].app.id)));
                    let mut words: Vec<_> = all.iter().take(3).map(start).collect();
                    let act = Act::Go(Place::Programs(Some(kind)));
                    if all.len() > 3 {
                        words.push((format!("{} more\u{2026}", all.len() - 3), act.clone()));
                    }
                    let first = all.iter().max_by_key(|i| self.progs.all[**i].uses).map(|i| format!("shell:AppsFolder\\{}", self.progs.all[*i].app.id).into());
                    Shelf { title: KINDS[kind].into(), art: if kind < EMPTY { Ok(kind) } else { Err(first) }, words, act: Some(act) }
                })
                .collect();
            high = 14.0 + self.shelves(ui, vec2(list.min.x + 8.0, top + 14.0), list.width() - 16.0, list, all, acts);
        }
        ui.clip = whole;
        self.page_bar(ui, bar, list, high);
    }

    /// The scroll bar beside a list that is this high.
    pub(super) fn page_bar(&mut self, ui: &mut Ui, bar: f32, list: Rect, high: f32) {
        if high > list.height()
            && let Some(a) = self.art
        {
            window::bar(ui, a[4], 0, bar, list, (list.min.y + 4.0, list.max.y - 34.0), high, &mut self.scroll);
        } else {
            self.scroll = 0.0;
        }
    }

    /// One program: a click starts it, the arrow and the right button open a menu.
    fn card(&mut self, ui: &mut Ui, b: Rect, i: usize, acts: &mut Vec<Act>) {
        let p = &self.progs.all[i];
        let (app, uses, last) = (p.app.clone(), p.uses, p.last);
        let start = format!("shell:AppsFolder\\{}", app.id);
        let main = look::press(ui, Id::new(("program", &app.id)), &app.name, Rect { max: vec2(b.max.x - 22.0, b.max.y), ..b });
        let more = look::press(ui, Id::new(("program menu", &app.id)), &format!("More for {}", app.name), Rect { min: vec2(b.max.x - 22.0, b.min.y), ..b });
        let down = vec2(0.0, 1.0);
        let upper = rect(b.min.x, b.min.y, b.width(), b.height() - 19.0);
        let strip = Rect { min: vec2(b.min.x, upper.max.y), ..b };
        let lit = main.hovered || more.hovered;
        let mut q = ui.painter();
        q.fill(strip, 5.0, Color::white(if lit { 0.6 } else { 0.25 }));
        q.stroke(strip.shrink(0.5), 5.0, 1.0, Color::hex(0xB9D2F0).alpha(0.8));
        q.gradient(upper, 5.0, Color::white(0.95), Color::hex(0xD9E6F6).alpha(if lit { 0.95 } else { 0.7 }), down);
        q.gradient(rect(b.min.x + 1.0, b.min.y + 1.0, 52.0, upper.height() - 2.0), 5.0, Color::hex(0x9DBEE8).alpha(0.75), Color::hex(0xD9E6F6).alpha(0.1), down);
        q.stroke(upper.shrink(0.5), 5.0, 1.0, Color::hex(if lit { 0x5F9BE6 } else { 0x9DC0EC }));
        for n in 0..4 {
            q.fill(rect(b.max.x - 16.0 + n as f32, b.min.y + 11.0 + n as f32, 8.0 - 2.0 * n as f32, 1.0), 0.0, ORANGE);
        }
        drop(q);
        self.small(ui, Path::new(&start), 0, rect(b.min.x + 9.0, b.min.y + 12.0, 34.0, 34.0));
        let x = b.min.x + 60.0;
        let l = look::fit(ui, &app.name, &TextStyle::new(10.8).weight(Weight::Semibold), b.max.x - 22.0 - x);
        ui.painter().text(vec2(x, (b.min.y + 14.0 - l.size.y / 2.0).round()), &l, Color::hex(0x4A5663));
        let usage = format!("Usage: {}", match uses { 0..=4 => "rare", 5..=29 => "frequent", _ => "very frequent" });
        let last = if last == 0 { String::new() } else { format!("Last use: {}", when(last).split(' ').next().unwrap_or_default()) };
        for (n, words) in [usage, last].iter().enumerate() {
            let l = look::fit(ui, words, &TextStyle::new(10.0), b.max.x - 6.0 - x);
            ui.painter().text(vec2(x, (b.min.y + 30.0 + 14.0 * n as f32 - l.size.y / 2.0).round()), &l, GREY.alpha(0.8));
        }
        look::line(ui, "Open", 10.6, Weight::Semibold, ORANGE, x, strip.center().y);
        ui.focus_ring(main.id, b, 5.0);
        ui.focus_ring(more.id, more.rect, 5.0);
        if main.clicked {
            acts.push(Act::Start(start));
        } else if more.clicked || more.secondary_clicked || main.secondary_clicked {
            let pinned = pins::load().unwrap_or_default().apps().iter().any(|a| apps::is_called(&app.name, &a.0));
            let items = vec![
                item("Open", Act::Start(start)),
                split(),
                item(if pinned { "Unpin from Start" } else { "Pin to Start" }, Act::Programs(Do::Pin(app.name.clone()))),
                item("Remove in Windows settings\u{2026}", Act::Start("ms-settings:appsfeatures".into())),
            ];
            acts.push(Act::Menu(ui.ctx.pointer_or(vec2(b.max.x - 20.0, b.min.y + 18.0)), items));
        }
    }
}
