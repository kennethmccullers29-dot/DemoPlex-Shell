//! "Group by album" on the page "my Pictures & Videos", after the screen "Patriotic Pics" of 2002: every folder with
//! pictures and every album of the user is a clear folder with its first picture in it and how many there are. The one
//! that is chosen stands large above them.

use super::albums::Do;
use super::*;
use crate::notes::Book;
use crate::picture::Picture;
use crate::shelf::DAY;
use windows::Win32::UI::Shell::SIIGBF_THUMBNAILONLY;

/// The clear folder, and beside it what lies over its picture.
pub const ART: &[u8] = include_bytes!("../../assets/files-folder.png");
const SHEET: Vec2 = vec2(800.0, 350.0);
/// The size of the folder in the original.
const FOLDER: Vec2 = vec2(80.0, 70.0);
/// Where the picture is in it.
const INSIDE: Rect = Rect { min: vec2(6.5, 9.5), max: vec2(73.5, 66.0) };
/// The part of the picture made by `properties::standing` that isn't empty, and the size of all of it.
const STANDS: Rect = Rect { min: vec2(110.0, 160.0), max: vec2(350.0, 450.0) };
const STAGE: Vec2 = vec2(452.0, 560.0);
/// What people wrote.
const SAID: Color = Color::hex(0xC87A14);

/// How the page groups its pictures.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Span {
    Day,
    Month,
    Album,
}

/// Pictures that belong together.
#[derive(Clone, Debug)]
pub struct Roll {
    pub name: String,
    /// Where it opens: a folder, or an album that the user made.
    pub place: Place,
    /// What happened first comes first.
    pub files: Vec<usize>,
    /// When its last picture was taken.
    pub newest: u64,
    pub size: u64,
}

/// All of them, by when their last picture was taken, with words for that.
pub fn rolls(all: &[Entry], filter: &Filter, sort: By, book: &Book, now: u64, name_of: impl Fn(&Path) -> String) -> Vec<(String, Vec<Roll>)> {
    let mut fit = shelf::pictures(all, filter, book);
    fit.sort_by(|a, b| all[*a].taken.cmp(&all[*b].taken).then_with(|| shelf::natural(&all[*a].name, &all[*b].name)));
    let mut folders: std::collections::BTreeMap<&Path, Vec<usize>> = Default::default();
    for i in &fit {
        folders.entry(all[*i].path.parent().unwrap_or(Path::new(""))).or_default().push(*i);
    }
    let at: HashMap<&PathBuf, usize> = fit.iter().map(|i| (&all[*i].path, *i)).collect();
    let roll = |name: String, place: Place, files: Vec<usize>| {
        let newest = files.iter().map(|i| all[*i].taken).max()?;
        Some(Roll { name, place, newest, size: files.iter().map(|i| all[*i].size).sum(), files })
    };
    let mut found: Vec<Roll> = folders.into_iter().filter_map(|(f, files)| roll(name_of(f), Place::Shots(f.into()), files)).collect();
    // These keep the order that the user gave them.
    found.extend(book.albums.iter().filter_map(|a| roll(a.name.clone(), Place::Albums(Some(a.name.clone())), a.files.iter().filter_map(|f| at.get(f).copied()).collect())));
    found.sort_by(|a, b| {
        let by = match sort {
            By::Name => std::cmp::Ordering::Equal,
            By::Size => b.size.cmp(&a.size),
            _ => b.newest.cmp(&a.newest),
        };
        by.then_with(|| shelf::natural(&a.name, &b.name))
    });
    let this = shelf::date(now);
    let mut boxes: std::collections::BTreeMap<u64, (String, Vec<Roll>)> = Default::default();
    for r in found {
        let d = shelf::date(r.newest);
        let (order, what) = match (now / DAY).saturating_sub(r.newest / DAY) {
            0 => (0, "Today".into()),
            1 => (1, "Yesterday".into()),
            2..=6 => (2, "The last 7 days".into()),
            _ if (d.wYear, d.wMonth) == (this.wYear, this.wMonth) => (3, "Earlier this month".into()),
            _ if d.wYear == this.wYear => (4, "Earlier this year".into()),
            _ => (70_000 - d.wYear as u64, d.wYear.to_string()),
        };
        boxes.entry(order).or_insert((what, Vec::new())).1.push(r);
    }
    boxes.into_values().collect()
}

/// "3 pictures, 1 video"
fn count(files: &[usize], all: &[Entry]) -> String {
    let videos = files.iter().filter(|i| all[**i].kind == Kind::Video).count();
    let some = |n: usize, one: &str| (n > 0).then(|| format!("{n} {one}{}", if n == 1 { "" } else { "s" }));
    [some(files.len() - videos, "picture"), some(videos, "video")].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Puts a picture on another one, whose upper left corner is at `x`, `y`. All of it has to fit.
fn put(to: &mut Picture, p: &Picture, x: u32, y: u32) {
    for (n, c) in p.rgba.chunks_exact(4).enumerate() {
        let n = n as u32;
        let i = ((y + n / p.width) * to.width + x + n % p.width) as usize * 4;
        let (new, was) = (c[3] as f32 / 255.0, to.rgba[i + 3] as f32 / 255.0);
        let all = new + was * (1.0 - new);
        if all > 0.0 {
            (0..3).for_each(|k| to.rgba[i + k] = ((c[k] as f32 * new + to.rgba[i + k] as f32 * was * (1.0 - new)) / all).round() as u8);
            to.rgba[i + 3] = (all * 255.0).round() as u8;
        }
    }
}

/// The folder with this picture in it, as it stands above the list.
pub fn standing(photo: Option<Picture>) -> Option<Picture> {
    let art = picture::from_png(ART).ok()?;
    let (w, h) = (art.width / 2, art.height);
    let mut to = art.part([0, 0, w, h], w, h);
    if let Some(p) = photo {
        let k = w as f32 / FOLDER.x;
        let s = (INSIDE.width() * k / p.width as f32).min(INSIDE.height() * k / p.height as f32);
        let (pw, ph) = (((p.width as f32 * s) as u32).max(1), ((p.height as f32 * s) as u32).max(1));
        let c = INSIDE.center() * k;
        put(&mut to, &p.part([0, 0, p.width, p.height], pw, ph), c.x as u32 - pw / 2, c.y as u32 - ph / 2);
    }
    put(&mut to, &art.part([w, 0, w, h], w, h), 0, 0);
    Some(properties::standing(&to, false, true))
}

impl Files {
    /// Whether the page shows folders and albums in place of single pictures.
    pub(super) fn by_album(&self) -> bool {
        self.place == Place::Pictures && self.pics.span == Span::Album && !self.makes()
    }

    pub(super) fn arrange_rolls(&mut self) {
        self.pics.rolls = if self.pics.span == Span::Album {
            rolls(&self.entries, &self.filter, self.pics.sort, &self.pics.book, shelf::now(), |f| self.name_of(f))
        } else {
            Vec::new()
        };
    }

    fn seen_rolls(&self) -> impl Iterator<Item = &Roll> {
        self.pics.rolls.iter().filter(|b| !self.closed.contains(&b.0)).flat_map(|b| &b.1)
    }

    /// The one that is chosen.
    pub(super) fn roll(&self) -> Option<&Roll> {
        let at = self.pics.roll.as_ref().filter(|_| self.by_album())?;
        self.pics.rolls.iter().flat_map(|b| &b.1).find(|r| r.place == *at)
    }

    pub(super) fn files_of_roll(&self) -> Vec<PathBuf> {
        self.roll().map_or(Vec::new(), |r| r.files.iter().map(|i| self.entries[*i].path.clone()).collect())
    }

    /// The picture that stands for it: the first one, or a video if there is no other.
    fn first_of(&self, r: &Roll) -> Option<Entry> {
        let first = r.files.iter().find(|i| self.entries[**i].kind == Kind::Picture).or(r.files.first())?;
        self.entries.get(*first).cloned()
    }

    /// Chooses the one before or after.
    fn next_roll(&mut self, by: isize) {
        let all: Vec<Place> = self.seen_rolls().map(|r| r.place.clone()).collect();
        let to = match all.iter().position(|p| Some(p) == self.pics.roll.as_ref()) {
            Some(at) => at.saturating_add_signed(by).min(all.len() - 1),
            None => 0,
        };
        if let Some(p) = all.get(to) {
            self.pics.roll = Some(p.clone());
            self.follow = true;
        }
    }

    pub(super) fn take_standing(&mut self, ctx: &mut Context, key: u64, p: Option<Picture>) {
        if self.pics.stands.0 == key {
            self.pics.stands.1 = p.map(|p| (p.upload(ctx), ctx.time));
        }
    }

    /// The folder that is chosen, large, with what is known about it. Returns how high all of it is.
    pub(super) fn roll_preview(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) -> f32 {
        let Some(r) = self.roll().cloned() else { return 0.0 };
        let Some(first) = self.first_of(&r) else { return 0.0 };
        let high = (area.height() * 0.36).clamp(150.0, 220.0).round();
        let key = moves::hash((&first.path, first.changed));
        if self.pics.stands.0 != key {
            if let Some((old, _)) = self.pics.stands.1.take() {
                ui.ctx.remove_image(old);
            }
            self.pics.stands.0 = key;
            let (path, to, waker) = (first.path.clone(), self.news.0.clone(), self.waker.clone());
            shell::aside(move || {
                let _ = to.send(News::Stands(key, standing(picture::from_path(&path, 512, SIIGBF_THUMBNAILONLY))));
                if let Some(w) = waker {
                    w.wake();
                }
            });
        }
        let k = high / STANDS.height();
        let to = rect(area.min.x + 20.0, area.min.y + 2.0, STANDS.width() * k, high);
        if let Some((image, since)) = self.pics.stands.1 {
            let t = if self.still { 1.0 } else { ((ui.ctx.time - since) / 0.18).clamp(0.0, 1.0) as f32 };
            if t < 1.0 {
                ui.ctx.request_repaint();
            }
            let from = Rect { min: vec2(STANDS.min.x / STAGE.x, STANDS.min.y / STAGE.y), max: vec2(STANDS.max.x / STAGE.x, STANDS.max.y / STAGE.y) };
            ui.painter().image(to, 0.0, image, from, Color::white(t));
            let l = ui.layout_text(&r.files.len().to_string(), &TextStyle::new((19.0 * high / 200.0).round()));
            ui.painter().text(vec2((to.min.x + 28.0 * k).round(), (to.min.y + 186.0 * k - l.size.y / 2.0).round()), &l, Color::hex(0x7F8899).alpha(t));
        }
        for (label, x, by) in [("Previous", 7.0, -1), ("Next", 21.0, 1)] {
            let c = area.min + vec2(x, 16.0);
            let r = look::press(ui, Id::new(("roll", label)), label, Rect::from_center_size(c, vec2(14.0, 18.0)));
            pictures::arrow(ui, c, by < 0, if r.hovered { DEEP } else { LIGHT });
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked {
                self.next_roll(by);
            }
        }

        let (x, end) = (to.max.x + 20.0, area.max.x - 6.0);
        // The first word is lighter, as in "Patriotic Pics".
        let cut = r.name.find(' ').map_or(0, |i| i + 1);
        let style = TextStyle::new(17.5);
        let a = look::fit(ui, &r.name[..cut], &style, end - x);
        let b = look::fit(ui, &r.name[cut..], &style, (end - x - a.size.x).max(0.0));
        let mut y = area.min.y + 20.0;
        ui.painter().text(vec2(x, (y - b.size.y / 2.0).round()), &a, LIGHT);
        ui.painter().text(vec2(x + a.size.x, (y - b.size.y / 2.0).round()), &b, DEEP);
        y += 19.0;
        look::line(ui, if matches!(r.place, Place::Shots(_)) { "Folder of pictures" } else { "Photo Album" }, 10.8, Weight::Regular, GREY, x, y);
        y += 25.0;
        let last = r.newest / DAY;
        let oldest = r.files.iter().map(|i| self.entries[*i].taken / DAY).min().unwrap_or(last);
        let mut keywords: Vec<&String> = Vec::new();
        for k in r.files.iter().filter_map(|i| self.pics.book.notes.get(&self.entries[*i].path)).flat_map(|n| &n.keywords) {
            if !keywords.contains(&k) {
                keywords.push(k);
            }
        }
        let keywords = keywords.into_iter().cloned().collect::<Vec<_>>().join(", ");
        let mut lines = vec![("Size:", format!("{} \u{2013} {}", count(&r.files, &self.entries), shelf::size(r.size)), NAME), ("Taken:", shelf::long(oldest), NAME)];
        if last != oldest {
            lines.push(("until:", shelf::long(last), NAME));
        }
        if !keywords.is_empty() {
            lines.push(("Keywords:", keywords, SAID));
        }
        for (label, value, color) in lines {
            look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
            let l = look::fit(ui, &value, &TextStyle::new(10.8), (end - x - 72.0).max(20.0));
            ui.painter().text(vec2(x + 72.0, (y - l.size.y / 2.0).round()), &l, color);
            y += 18.0;
        }
        if let Place::Shots(folder) = &r.place {
            // The window "File Properties" keeps it.
            let said = self.pics.book.notes.get(folder).map(|n| n.comment.replace('\n', " ")).filter(|c| !c.is_empty());
            let links = [("Comments:", said.unwrap_or_else(|| "<Click to add comments>".into()), SAID), ("Stored in:", folder.parent().map_or(String::new(), |p| self.name_of(p)), DEEP)];
            for (n, (label, value, color)) in links.into_iter().enumerate() {
                look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
                let l = look::fit(ui, &value, &TextStyle::new(10.8), (end - x - 72.0).max(20.0));
                let b = rect(x + 70.0, y - 9.0, l.size.x + 4.0, 18.0);
                let r = look::press(ui, Id::new(("about roll", n)), &format!("{label} {value}"), b);
                ui.painter().text(vec2(x + 72.0, (y - l.size.y / 2.0).round()), &l, color);
                if r.hovered {
                    ui.painter().fill(rect(x + 72.0, y + 7.0, l.size.x, 1.0), 0.0, color.alpha(0.5));
                }
                ui.focus_ring(r.id, b, 3.0);
                if r.clicked && n == 0 {
                    self.about_folder(folder);
                } else if r.clicked && let Some(p) = folder.parent() {
                    acts.push(Act::Go(Place::Folder(p.into())));
                }
                y += 18.0;
            }
        }
        high + 6.0
    }

    fn about_folder(&self, folder: &Path) {
        if let Err(e) = properties::show(self.hwnd, &[folder.into()]) {
            eprintln!("can't show the properties: {e}");
        }
    }

    /// The boxes with the folders, in place of the list of pictures.
    pub(super) fn rolls_page(&mut self, ui: &mut Ui, area: Rect, bar: f32, acts: &mut Vec<Act>) {
        let s = (self.size * 1.7 / FOLDER.x).max(0.6);
        let size = vec2((FOLDER.x * s).round(), (FOLDER.y * s).round());
        let pitch = size + vec2(34.0, 36.0);
        let wide = area.width() - 4.0;
        let columns = ((wide - 8.0) / pitch.x).floor().max(1.0) as usize;
        let boxes = std::mem::take(&mut self.pics.rolls);

        // Where everything goes, from the top of the list.
        let mut y = 1.0;
        let (mut heads, mut cells) = (Vec::new(), Vec::new());
        for (what, all) in &boxes {
            let folded = self.closed.contains(what);
            let top = y;
            y += 30.0;
            if !folded {
                cells.extend(all.iter().enumerate().map(|(n, r)| (rect(6.0 + (n % columns) as f32 * pitch.x, y + (n / columns) as f32 * pitch.y, pitch.x - 6.0, pitch.y - 4.0), r)));
                y += all.len().div_ceil(columns) as f32 * pitch.y;
            }
            heads.push((rect(0.0, top, wide, y - top), what, folded));
            y += 9.0;
        }
        let height = y + 12.0;

        let mut to = None;
        if !self.typing && self.menu.is_none() && !cells.is_empty() && !ui.ctx.input.modifiers.alt {
            let at = cells.iter().position(|c| Some(&c.1.place) == self.pics.roll.as_ref());
            let row = |down: bool| {
                let from = cells[at?].0;
                let far = |r: &Rect| ((r.min.y - from.min.y).abs() * 100.0 + (r.min.x - from.min.x).abs()) as i64;
                (0..cells.len()).filter(|i| if down { cells[*i].0.min.y > from.min.y + 1.0 } else { cells[*i].0.min.y < from.min.y - 1.0 }).min_by_key(|i| far(&cells[*i].0)).or(at)
            };
            for (key, _) in &ui.ctx.input.keys {
                to = match key {
                    Key::Left => Some(at.map_or(0, |i| i.saturating_sub(1))),
                    Key::Right => Some(at.map_or(0, |i| (i + 1).min(cells.len() - 1))),
                    Key::Up => row(false).or(Some(0)),
                    Key::Down => row(true).or(Some(0)),
                    Key::Home => Some(0),
                    Key::End => Some(cells.len() - 1),
                    _ => to,
                };
            }
        }
        if let Some(i) = to {
            self.pics.roll = Some(cells[i].1.place.clone());
            self.follow = true;
            ui.ctx.request_repaint();
        }
        if std::mem::take(&mut self.follow) && let Some((r, _)) = cells.iter().find(|c| Some(&c.1.place) == self.pics.roll.as_ref()) {
            self.scroll = self.scroll.min(r.min.y - 32.0).max(r.max.y + 4.0 - area.height()).max(0.0);
        }

        let (whole, opacity) = (ui.clip, ui.opacity);
        ui.clip = area.intersect(whole);
        ui.opacity *= self.fresh(ui.ctx, Id::new("rolls"), (self.pics.sort.word(), boxes.len()));
        let by = vec2(area.min.x, area.min.y - self.scroll);
        // A click beside them chooses none.
        if ui.interact(Id::new("back of rolls"), area, Sense::Press).pressed {
            self.pics.roll = None;
        }
        for (b, what, folded) in heads {
            let b = b.translate(by);
            if !b.intersects(&area) {
                continue;
            }
            let mut p = ui.painter();
            let b = b.shrink(0.5);
            p.gradient(b, 6.0, Color::hex(0xC9DDF6).alpha(0.75), Color::hex(0xDCE8F7).alpha(0.35), vec2(0.0, 1.0));
            p.stroke(b, 6.0, 1.0, Color::hex(0x8DB6E8).alpha(0.8));
            let head = rect(b.min.x, b.min.y, b.width(), 26.0);
            let r = look::press(ui, Id::new(("roll box", what)), what, head);
            look::line(ui, what, 12.6, Weight::Regular, if r.hovered { DEEP } else { LIGHT }, b.min.x + 11.0, b.min.y + 13.0);
            let mut from = rect(23.0, 120.0, 21.0, 21.0);
            if folded {
                (from.min.y, from.max.y) = (from.max.y - 1.0, from.min.y - 1.0);
            }
            self.part(ui, from, rect(b.max.x - 24.0, b.min.y + 5.0, 17.0, 17.0));
            ui.focus_ring(r.id, head, 5.0);
            if r.clicked && !self.closed.remove(what) {
                self.closed.insert(what.clone());
            }
        }
        for (b, roll) in cells {
            let b = b.translate(by);
            let Some(first) = self.first_of(roll).filter(|_| b.intersects(&area)) else { continue };
            let r = look::press(ui, Id::new(("roll", format!("{:?}", roll.place))), &format!("{}, {}", roll.name, count(&roll.files, &self.entries)), b);
            let on = self.pics.roll.as_ref() == Some(&roll.place);
            let level = self.level(ui.ctx, r.id, if on { 1.0 } else if r.hovered { 0.4 } else { 0.0 });
            ui.painter().fill(b, 3.0, Color::hex(0x8FB8E6).alpha(0.55 * level));
            ui.painter().stroke(b.shrink(0.5), 3.0, 1.0, Color::hex(0x5A8FCC).alpha(0.6 * level));
            let to = Rect::from_min_size(vec2((b.center().x - size.x / 2.0).round(), b.min.y + 6.0), size);
            self.folder_part(ui, 0.0, to);
            let inside = Rect { min: to.min + INSIDE.min * s, max: to.min + INSIDE.max * s };
            // Half of it is empty when it stands upright, as in the original.
            let points = inside.width().max(inside.height()) * desk::scale();
            let want = [96, 256].into_iter().find(|w| *w as f32 >= points).unwrap_or(256);
            ask(&mut self.images, &self.wanted, &first.path, first.changed, want, self.frame);
            if let Some((image, full)) = self.images[&first.path].image {
                let r = Rect::from_center_size(inside.center(), full * (inside.width() / full.x).min(inside.height() / full.y));
                ui.painter().image(r, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            self.folder_part(ui, SHEET.x / 2.0, to);
            let l = ui.layout_text(&roll.files.len().to_string(), &TextStyle::new((10.4 * s).max(9.0).round()));
            ui.painter().text(vec2((to.min.x + 6.0 * s).round(), (to.min.y + 60.0 * s - l.size.y / 2.0).round()), &l, Color::hex(0x6F7889));
            let l = look::fit(ui, &roll.name, &TextStyle::new(10.8).weight(if on { Weight::Semibold } else { Weight::Regular }), b.width() - 6.0);
            ui.painter().text(vec2((b.center().x - l.size.x / 2.0).round(), (to.max.y + 12.0 - l.size.y / 2.0).round()), &l, NAME);
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked || r.secondary_clicked {
                self.pics.roll = Some(roll.place.clone());
                ui.ctx.request_repaint();
            }
            if r.double_clicked {
                acts.push(Act::Go(roll.place.clone()));
            } else if r.secondary_clicked {
                let mut items = vec![item("Open", Act::Go(roll.place.clone())), item("Play as slide show", Act::Show { plays: true }), split()];
                match &roll.place {
                    Place::Albums(Some(name)) => items.extend([
                        item("Change\u{2026}", Act::Pics(Do::Make(Some(name.clone())))),
                        item("Delete\u{2026}", Act::Pics(Do::Ask(name.clone()))),
                    ]),
                    Place::Shots(f) => items.push(item("View as folder", Act::Go(Place::Folder(f.clone())))),
                    _ => {}
                }
                acts.push(Act::Menu(ui.ctx.pointer_or(b.center()), items));
            }
        }
        if boxes.is_empty() {
            let why = match () {
                _ if self.busy => "Looking\u{2026}",
                _ if self.filter != Filter::default() => "Nothing here fits the filter.",
                _ => "Pictures and videos that you keep in my Pictures and my Videos are shown here.",
            };
            let l = ui.layout_text(why, &TextStyle::new(12.0).wrap(area.width() - 20.0));
            ui.painter().text(area.min + vec2(8.0, 12.0), &l, GREY);
        }
        self.pics.rolls = boxes;
        (ui.clip, ui.opacity) = (whole, opacity);
        if let Some(a) = self.art {
            window::bar(ui, a[4], 0, bar, area, (area.min.y + 4.0, area.max.y - 40.0), height, &mut self.scroll);
        }
    }

    fn folder_part(&self, ui: &mut Ui, x: f32, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[13], SHEET, rect(x, 0.0, SHEET.x / 2.0, SHEET.y), to);
        }
    }
}
