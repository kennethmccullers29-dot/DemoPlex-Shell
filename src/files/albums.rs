//! The albums of "my Pictures & Videos", after the screens of 2002: books with a spiral, the banner above the pictures,
//! what the user writes about them, and the three steps "Find", "Choose images" and "Your list" that make an album.

use super::*;
use crate::notes::{self, Album, Note};

/// The size of the picture with the parts of this page.
pub const SHEET: Vec2 = vec2(604.0, 310.0);
/// The design of the banner.
const BANNER: Vec2 = vec2(604.0, 206.0);
const BOOK: Rect = Rect { min: vec2(190.0, 50.0), max: vec2(306.0, 132.0) };
const RED: Color = Color::hex(0xB03A2E);

#[derive(Clone, Debug)]
pub enum Do {
    /// Makes an album, or changes the one with this name.
    Make(Option<String>),
    /// Takes a picture into the list, or out of it.
    Pick(PathBuf),
    Preview,
    Keep,
    Cancel,
    Play(String),
    /// Asks before it deletes.
    Ask(String),
    Delete(String),
    /// Gives a keyword to the pictures that are chosen, or takes it off.
    Mark(String, bool),
    Edit,
    Import,
}

/// An album that is being made.
#[derive(Default)]
pub struct Making {
    old: Option<String>,
    pub name: String,
    pub files: Vec<PathBuf>,
    scroll: f32,
    error: Option<&'static str>,
}

/// An album on the page: how many pictures are there, and the first of them with its time.
pub struct Cover {
    pub name: String,
    pub count: usize,
    first: Option<(PathBuf, u64)>,
}

/// What is being written about a picture.
#[derive(Default)]
pub struct Writing {
    path: PathBuf,
    comment: String,
    keywords: String,
    view: (f32, f32),
}

/// A white box with a tick.
pub fn tick(ui: &mut Ui, r: Rect, on: bool, hovered: bool) {
    let mut p = ui.painter();
    p.gradient(r, 0.0, Color::WHITE, Color::hex(0xDDE8F5), vec2(0.0, 1.0));
    p.stroke(r, 0.0, 1.0, Color::hex(if hovered { 0x2A7BE0 } else { 0x4A7FC4 }));
    if on {
        let c = r.center();
        p.line(c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0), 1.8, Color::hex(0x2A7BE0));
        p.line(c + vec2(-1.0, 3.0), c + vec2(4.0, -3.5), 1.8, Color::hex(0x2A7BE0));
    }
}

impl Files {
    /// The album that is open.
    pub(super) fn album(&self) -> Option<&str> {
        if let Place::Albums(Some(name)) = &self.place { Some(name) } else { None }
    }

    /// Whether an album is being made on this page.
    pub(super) fn makes(&self) -> bool {
        self.place == Place::Pictures && self.pics.making.is_some()
    }

    pub(super) fn album_part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[12], SHEET, from, to);
        }
    }

    /// Whether a picture is in the list of the album that is being made.
    pub(super) fn tick_of(&self, ui: &mut Ui, path: &Path, at: Vec2, hovered: bool) {
        if self.makes() && let Some(m) = &self.pics.making {
            tick(ui, Rect::from_min_size(at, Vec2::splat(13.0)), m.files.iter().any(|f| f == path), hovered);
        }
    }

    /// Reads what is known about the pictures.
    pub(super) fn read_book(&mut self) {
        if let Some(b) = notes::load() {
            self.pics.book = b;
        }
        if self.place == Place::Albums(None) {
            let cover = |a: &Album| {
                let there: Vec<(PathBuf, u64)> = a.files.iter().filter_map(|f| Some((f.clone(), f.metadata().ok()?))).map(|(f, m)| (f, shelf::changed(&m))).collect();
                Cover { name: a.name.clone(), count: there.len(), first: there.into_iter().next() }
            };
            self.pics.covers = self.pics.book.albums.iter().map(cover).collect();
        }
    }

    /// Changes what is known about the pictures. Returns whether that could be kept.
    pub(super) fn change_book(&mut self, f: impl FnOnce(&mut notes::Book)) -> bool {
        match notes::edit(f) {
            Ok(b) => {
                self.pics.book = b;
                self.arrange();
                true
            }
            Err(e) => {
                self.error = Some(format!("This can\u{2019}t be kept: {e}"));
                false
            }
        }
    }

    /// The pictures that are meant: those that are chosen, or else the one in the large preview.
    pub(super) fn meant(&self) -> Vec<PathBuf> {
        let mut files = if self.by_album() { self.files_of_roll() } else { self.chosen() };
        if files.is_empty() && self.last.is_some() {
            files.extend(self.shown().map(|i| self.entries[i].path.clone()));
        }
        files
    }

    #[cfg(test)]
    pub fn delete_album(&mut self, name: &str) {
        self.pushed.push(Act::Pics(Do::Delete(name.into())));
    }

    #[cfg(test)]
    pub fn edit_picture(&mut self) {
        self.pushed.push(Act::Pics(Do::Edit));
    }

    #[cfg(test)]
    pub fn import_pictures(&mut self) {
        self.pushed.push(Act::Pics(Do::Import));
    }

    /// Starts with a new album, or with the one of this name.
    #[cfg(test)]
    pub fn make_album(&mut self, name: Option<&str>) {
        self.pushed.push(Act::Pics(Do::Make(name.map(Into::into))));
    }

    pub(super) fn pics_act(&mut self, ctx: &mut Context, what: Do) {
        match what {
            Do::Make(old) => {
                let files = match &old {
                    Some(name) => self.pics.book.album(name).map_or(Vec::new(), |a| a.files.clone()),
                    None => self.chosen(),
                };
                self.keep_note();
                self.pics.making = Some(Making { name: old.clone().unwrap_or_default(), old, files, ..Default::default() });
                self.go(Place::Pictures);
            }
            Do::Pick(path) => {
                if let Some(m) = &mut self.pics.making {
                    match m.files.iter().position(|f| *f == path) {
                        Some(i) => _ = m.files.remove(i),
                        None => {
                            m.files.push(path.clone());
                            m.scroll = f32::MAX;
                        }
                    }
                    m.error = None;
                    // The arrow keys go on from here.
                    (self.last, self.from) = (Some(path.clone()), Some(path));
                }
            }
            Do::Preview => {
                let files = self.pics.making.as_ref().map_or(Vec::new(), |m| m.files.clone());
                self.show_files(ctx, &files, true);
            }
            Do::Play(name) => {
                let files = self.pics.book.album(&name).map_or(Vec::new(), |a| a.files.clone());
                self.show_files(ctx, &files, true);
            }
            Do::Keep => {
                let Some(m) = &mut self.pics.making else { return };
                let name = m.name.split_whitespace().collect::<Vec<_>>().join(" ");
                let taken = m.old.as_deref() != Some(&name) && self.pics.book.album(&name).is_some_and(|a| Some(&a.name) != m.old.as_ref());
                m.error = match () {
                    _ if m.files.is_empty() => Some("Choose some pictures first."),
                    _ if name.is_empty() => Some("The album needs a name."),
                    _ if taken => Some("There is an album with this name."),
                    _ => None,
                };
                if m.error.is_some() {
                    return;
                }
                let (old, new) = (m.old.clone(), Album { name: name.clone(), files: m.files.clone() });
                if self.change_book(|b| b.set_album(old.as_deref(), Some(new))) {
                    self.pics.making = None;
                    ctx.set_focus(None);
                    self.go(Place::Albums(Some(name)));
                }
            }
            Do::Cancel => {
                ctx.set_focus(None);
                self.pics.making = None;
            }
            Do::Ask(name) => {
                let at = ctx.pointer_or(ctx.screen.center());
                let sure = item("Delete the album. Its pictures stay.", Act::Pics(Do::Delete(name)));
                self.pushed.push(Act::Menu(at, vec![sure]));
            }
            Do::Delete(name) => {
                if self.change_book(|b| b.set_album(Some(&name), None)) {
                    if self.album().is_some() {
                        self.back.retain(|b| b.0 != self.place);
                        self.visit(Place::Albums(None), 0.0);
                    }
                    self.read_book();
                }
            }
            Do::Mark(keyword, on) => {
                self.keep_note();
                let files = self.meant();
                self.change_book(|b| files.iter().for_each(|f| b.mark(f, &keyword, on)));
                self.pics.writing = None;
            }
            Do::Edit => {
                ctx.set_focus(None);
                self.start_edit();
            }
            Do::Import => {
                ctx.set_focus(None);
                self.start_import();
            }
        }
    }

    /// Keeps what was typed about a picture.
    pub(super) fn keep_note(&mut self) {
        let Some(w) = &mut self.pics.writing else { return };
        let new = Note { keywords: notes::words(&w.keywords), comment: w.comment.trim().into() };
        w.keywords = new.keywords.join(", ");
        let path = w.path.clone();
        if self.pics.book.notes.get(&path).cloned().unwrap_or_default() != new {
            self.change_book(|b| b.set(&path, new));
        }
    }

    /// The comments and keywords of a picture, which can be typed here. Returns where they end.
    pub(super) fn note_fields(&mut self, ui: &mut Ui, e: &Entry, x: f32, y: f32, end: f32, acts: &mut Vec<Act>) -> f32 {
        if self.pics.writing.as_ref().is_none_or(|w| w.path != e.path) {
            self.keep_note();
            let note = self.pics.book.notes.get(&e.path).cloned().unwrap_or_default();
            self.pics.writing = Some(Writing { path: e.path.clone(), comment: note.comment, keywords: note.keywords.join(", "), view: (0.0, 0.0) });
        }
        let Some(mut w) = self.pics.writing.take() else { return y };
        let wide = (end - x - 72.0).max(40.0);
        let back = |ui: &mut Ui, r: Rect| {
            ui.painter().fill(r, 3.0, Color::white(0.75));
            ui.painter().stroke(r.shrink(0.5), 3.0, 1.0, LIGHT.alpha(0.45));
        };
        look::line(ui, "Comments:", 10.8, Weight::Regular, GREY, x, y);
        let b = rect(x + 68.0, y - 9.0, wide + 4.0, 42.0);
        back(ui, b);
        self.pics.view = w.view;
        let first = self.edit(ui, "comment", &mut w.comment, "< Type comments >", b.shrink2(vec2(5.0, 1.0)), 10.8, 0).1;
        w.view = self.pics.view;
        // The words of a picture that was changed in another window come with the next one.
        let y = y + 47.0;
        let l = ui.layout_text("Keywords", &TextStyle::new(10.8));
        let r = look::press(ui, Id::new("all keywords"), "Choose from all keywords", rect(x - 2.0, y - 9.0, l.size.x + 16.0, 18.0));
        ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, if r.hovered { DEEP } else { GREY });
        for n in 0..4 {
            ui.painter().fill(rect(x + l.size.x + 4.0 + n as f32, y - 1.0 + n as f32, 7.0 - 2.0 * n as f32, 1.0), 0.0, if r.hovered { LIGHT } else { DEEP });
        }
        ui.focus_ring(r.id, r.rect, 3.0);
        let b = rect(x + 68.0, y - 9.0, wide + 4.0, 19.0);
        back(ui, b);
        let (enter, second) = self.edit(ui, "keywords", &mut w.keywords, "< Family, Ella, Weekend >", b.shrink2(vec2(5.0, 1.0)), 10.8, 0);
        let typing = [first.id, second.id].iter().any(|i| ui.ctx.has_focus(*i));
        self.pics.writing = Some(w);
        if !typing || enter {
            self.keep_note();
        }
        if r.clicked {
            self.keep_note();
            let files = self.meant();
            let mut items = Vec::new();
            if files.len() > 1 {
                items.extend([maybe(&format!("For {} pictures:", files.len()), false, Act::Undo), split()]);
            }
            for k in self.pics.book.keywords().into_iter().take(24) {
                let on = files.iter().all(|f| self.pics.book.has(f, &k));
                items.push(Item { on, ..item(&k, Act::Pics(Do::Mark(k.clone(), !on))) });
            }
            if items.iter().all(|i| i.act.is_none()) {
                items = vec![maybe("Type the first keyword beside this", false, Act::Undo)];
            }
            acts.push(Act::Menu(vec2(r.rect.min.x, r.rect.max.y + 1.0), items));
        }
        y + 21.0
    }

    /// The name of the page with its picture and its large buttons. Returns how high all of it is.
    pub(super) fn pictures_banner(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) -> f32 {
        let high = (area.height() * 0.34).clamp(150.0, 206.0).round();
        // Without room for all of it, the frame is left out.
        let narrow = area.width() < 490.0;
        let left = if narrow { 178.0 } else { 0.0 };
        let s = (high / BANNER.y).min(area.width() / (BANNER.x - left));
        let o = vec2((area.center().x - (BANNER.x + left) * s / 2.0).round(), area.min.y);
        let whole = ui.clip;
        ui.clip = area.intersect(whole);
        self.album_part(ui, rect(0.0, 206.5, BANNER.x, 102.0), Rect::from_min_size(o, BANNER * s));
        ui.clip = whole;
        if !narrow {
            self.album_part(ui, rect(0.0, 0.0, 183.0, 192.0), rect(o.x + 8.0 * s, o.y + 8.0 * s, 174.0 * s, 182.0 * s));
        }
        let x = o.x + 200.0 * s;
        let blue = Color::hex(0x2163BC);
        let album = self.album().map(str::to_string);
        let shots = if let Place::Shots(f) = &self.place { Some(self.name_of(f)) } else { None };
        look::line(ui, if album.is_some() { "my Albums" } else if shots.is_some() { "my Pictures" } else { "Windows" }, (12.5 * s).max(10.0), Weight::Regular, blue, x, o.y + 32.0 * s);
        let style = TextStyle::new(34.0 * s);
        let (a, b) = match album.as_ref().or(shots.as_ref()) {
            Some(name) => (ui.layout_text("", &style), look::fit(ui, name, &style, area.max.x - x - 16.0)),
            None => (ui.layout_text("my ", &style), ui.layout_text("Pictures & Videos", &style)),
        };
        let at = vec2(x + 6.0 * s, (o.y + 58.0 * s - b.size.y / 2.0).round());
        ui.painter().text(at, &a, LIGHT);
        ui.painter().text(at + vec2(a.size.x, 0.0), &b, blue);
        let new = match &album {
            Some(name) => ("Change ", "Album", Act::Pics(Do::Make(Some(name.clone())))),
            None => ("Create ", "Album", Act::Pics(Do::Make(None))),
        };
        for (n, (deep, light, act)) in [("View ", "Slide Show", Act::Show { plays: true }), new, ("Print ", "Pictures", Act::Print)].into_iter().enumerate() {
            let c = vec2(o.x + (226.0 + 122.0 * n as f32) * s, o.y + 112.0 * s);
            let size = 10.8 * s.max(0.92);
            let (a, b) = (ui.layout_text(deep, &TextStyle::new(size).weight(Weight::Semibold)), ui.layout_text(light, &TextStyle::new(size)));
            let wide = a.size.x + b.size.x;
            let r = look::press(ui, Id::new(("banner", n)), &format!("{deep}{light}"), Rect::from_center_size(c + vec2(0.0, 10.0 * s), vec2(wide + 12.0, 78.0 * s)));
            let level = self.level(ui.ctx, r.id, r.hovered as u8 as f32);
            look::glow(&mut ui.painter(), r.rect, level);
            let icon = Rect::from_center_size(c - vec2(0.0, 1.0), vec2(54.0, 46.0) * s * (1.0 + 0.05 * level));
            self.album_part(ui, rect(190.0 + 56.0 * n as f32, 0.0, 54.0, 46.0), icon.translate(vec2(4.0 * s, 0.0)));
            let at = vec2((c.x - wide / 2.0).round(), (c.y + 37.0 * s - a.size.y / 2.0).round());
            ui.painter().text(at, &a, DEEP);
            ui.painter().text(at + vec2(a.size.x, 0.0), &b, if r.hovered { DEEP } else { blue });
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked {
                acts.push(act);
            }
        }
        (BANNER.y * s).round() + 4.0
    }

    /// An album as a book with a spiral. `to` is where it lies.
    fn book(&mut self, ui: &mut Ui, first: Option<&(PathBuf, u64)>, to: Rect) {
        self.album_part(ui, BOOK, to);
        let s = to.width() / BOOK.width();
        let page = Rect { min: to.min + vec2(22.0, 11.0) * s, max: to.min + vec2(107.0, 75.0) * s };
        let Some((path, changed)) = first else { return };
        ask(&mut self.images, &self.wanted, path, *changed, 256, self.frame);
        let Some((image, size)) = self.images[path].image else { return };
        // Its middle fills the page.
        let shown = page.size() * (size.x / page.width()).min(size.y / page.height());
        let from = Rect::from_center_size(vec2(0.5, 0.5), vec2(shown.x / size.x, shown.y / size.y));
        ui.painter().image(page, 0.0, image, from, Color::WHITE);
    }

    /// The page with all albums.
    pub(super) fn albums_page(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        two(ui, "my ", "Albums", 16.5, area.min.x + 8.0, area.min.y + 20.0);
        let area = Rect { min: area.min + vec2(0.0, 42.0), ..area };
        if self.pics.covers.is_empty() {
            look::line(ui, "An album shows the pictures that you put together. The pictures stay where they are.", 11.2, Weight::Regular, GREY, area.min.x + 9.0, area.min.y + 6.0);
            if link(ui, Id::new("first album"), "Create ", "an album", area.min.x + 9.0, area.min.y + 28.0, false).0 {
                acts.push(Act::Pics(Do::Make(None)));
            }
            return;
        }
        let pitch = vec2(136.0, 138.0);
        let columns = (area.width() / pitch.x).floor().max(1.0) as usize;
        let whole = ui.clip;
        ui.clip = area.intersect(whole);
        let covers = std::mem::take(&mut self.pics.covers);
        for (n, c) in covers.iter().enumerate() {
            let at = area.min + vec2((n % columns) as f32 * pitch.x, (n / columns) as f32 * pitch.y - self.scroll);
            let b = Rect::from_min_size(at, pitch - vec2(8.0, 8.0));
            if !b.intersects(&area) {
                continue;
            }
            let r = look::press(ui, Id::new(("album", &c.name)), &format!("Album {}", c.name), b);
            let level = self.level(ui.ctx, r.id, r.hovered as u8 as f32);
            look::glow(&mut ui.painter(), b, level);
            self.book(ui, c.first.as_ref(), rect(b.min.x + 5.0, b.min.y + 6.0 - 2.0 * level, 116.0, 82.0));
            let count = format!("{} {}", c.count, if c.count == 1 { "picture" } else { "pictures" });
            for (text, y, color) in [(&c.name, 100.0, if r.hovered { DEEP } else { NAME }), (&count, 114.0, GREY)] {
                let l = look::fit(ui, text, &TextStyle::new(10.8), b.width() - 26.0);
                ui.painter().text(vec2(b.min.x + 21.0, (b.min.y + y - l.size.y / 2.0).round()), &l, color);
            }
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Act::Go(Place::Albums(Some(c.name.clone()))));
            } else if r.secondary_clicked {
                let name = || c.name.clone();
                acts.push(Act::Menu(
                    ui.ctx.pointer_or(b.center()),
                    vec![
                        item("Open", Act::Go(Place::Albums(Some(name())))),
                        maybe("Play this album", c.count > 0, Act::Pics(Do::Play(name()))),
                        item("Change\u{2026}", Act::Pics(Do::Make(Some(name())))),
                        split(),
                        item("Delete\u{2026}", Act::Pics(Do::Ask(name()))),
                    ],
                ));
            }
        }
        ui.clip = whole;
        let height = covers.len().div_ceil(columns) as f32 * pitch.y;
        self.pics.covers = covers;
        if let Some(a) = self.art.filter(|_| height > area.height()) {
            window::bar(ui, a[4], 0, bar, area, (area.min.y + 4.0, area.max.y - 40.0), height, &mut self.scroll);
        } else {
            self.scroll = 0.0;
        }
    }

    /// The third step beside the pictures, with the buttons below. Returns the room that is left for the pictures.
    pub(super) fn your_list(&mut self, ui: &mut Ui, page: Rect, acts: &mut Vec<Act>) -> Rect {
        let Some(mut m) = self.pics.making.take() else { return page };
        let step = |ui: &mut Ui, text: &str, x: f32| look::line(ui, text, 14.0, Weight::Regular, LIGHT, x, page.min.y + 16.0);
        let b = Rect { min: vec2(page.max.x - 186.0, page.min.y + 32.0), max: page.max - vec2(8.0, 54.0) };
        step(ui, "2. Choose images >", page.min.x + 7.0);
        step(ui, "3. Your list >", b.min.x + 4.0);
        let mut p = ui.painter();
        p.gradient(b, 5.0, Color::white(0.9), Color::white(0.45), vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 5.0, 1.0, LIGHT.alpha(0.55));
        drop(p);
        look::line(ui, "Name this album:", 10.8, Weight::Medium, LIGHT, b.min.x + 9.0, b.min.y + 13.0);
        let r = self.field(ui, b.min.x + 7.0, b.min.y + 23.0, b.width() - 16.0);
        let before = m.name.clone();
        if self.edit(ui, "album name", &mut m.name, "", r, 10.8, 0).0 {
            acts.push(Act::Pics(Do::Keep));
        }
        if m.name != before {
            m.error = None;
        }
        let list = Rect { min: vec2(b.min.x + 2.0, b.min.y + 50.0), max: b.max - vec2(2.0, 4.0) };
        let (whole, tall) = (ui.clip, 46.0);
        let most = (m.files.len() as f32 * tall - list.height()).max(0.0);
        m.scroll = (m.scroll - ui.scroll_wheel(Id::new("wheel list"), list, false, true).y).clamp(0.0, most);
        ui.clip = list.intersect(whole);
        if m.files.is_empty() {
            let l = ui.layout_text("Click the pictures that you want in the album.", &TextStyle::new(10.8).wrap(list.width() - 20.0));
            ui.painter().text(list.min + vec2(8.0, 6.0), &l, GREY);
        }
        for (n, f) in m.files.iter().enumerate() {
            let row = rect(list.min.x, list.min.y + n as f32 * tall - m.scroll, list.width(), tall);
            if !row.intersects(&list) {
                continue;
            }
            look::line(ui, &format!("{}.", n + 1), 10.8, Weight::Medium, LIGHT, row.min.x + 6.0, row.center().y);
            self.small(ui, f, self.entries.iter().find(|e| e.path == *f).map_or(0, |e| e.changed), rect(row.min.x + 28.0, row.min.y + 4.0, 48.0, 38.0));
            let x = row.min.x + 84.0;
            let (stem, ending) = (f.file_stem().unwrap_or_default().to_string_lossy(), f.extension().unwrap_or_default().to_string_lossy());
            for (text, y, color) in [(&stem, -7.0, LIGHT), (&ending, 7.0, GREY)] {
                let l = look::fit(ui, text, &TextStyle::new(10.8), row.max.x - x - 18.0);
                ui.painter().text(vec2(x, (row.center().y + y - l.size.y / 2.0).round()), &l, color);
            }
            let c = vec2(row.max.x - 10.0, row.center().y);
            let r = look::press(ui, Id::new(("take off", f)), &format!("Take {stem} off the list"), Rect::from_center_size(c, Vec2::splat(16.0)));
            for d in [vec2(3.0, 3.0), vec2(3.0, -3.0)] {
                ui.painter().line(c - d, c + d, 1.4, if r.hovered { RED } else { GREY.alpha(0.6) });
            }
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked {
                acts.push(Act::Pics(Do::Pick(f.clone())));
            }
        }
        ui.clip = whole;
        let y = page.max.y - 38.0;
        if let Some(why) = m.error {
            let l = look::fit(ui, why, &TextStyle::new(10.8).weight(Weight::Medium), page.width() - 330.0);
            ui.painter().text(vec2(page.min.x + 8.0, (y + 12.0 - l.size.y / 2.0).round()), &l, RED);
        }
        let keep = if m.old.is_some() { "Keep this album" } else { "Create this album" };
        for (label, x, wide, what) in [("Preview", 316.0, 84.0, Do::Preview), (keep, 224.0, 122.0, Do::Keep), ("Cancel", 94.0, 84.0, Do::Cancel)] {
            if look::button(ui, label, label, rect(page.max.x - x - 8.0, y, wide, 24.0)) {
                acts.push(Act::Pics(what));
            }
        }
        self.pics.making = Some(m);
        Rect { min: vec2(page.min.x, page.min.y + 26.0), max: vec2(b.min.x - 24.0, page.max.y - 46.0) }
    }
}
