//! The page "my Pictures & Videos" of the file window, after the screens of 2002: everything in both folders by the
//! day it was taken, with a large preview, a calendar and a slide show.

use std::cmp::Reverse;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Power::{ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT;

use super::albums::{Cover, Do, Making, Writing};
use super::*;
use crate::notes::Book;
use crate::shelf::DAY;

pub const TITLE: &str = "my Pictures & Videos";
/// Most pictures that the page shows.
const MANY: usize = 50_000;
/// How long the slide show shows a picture, in seconds, and how long the next one takes to come.
const STAY: f64 = 5.0;
const FADE: f64 = 0.6;
/// The size of the design of the sidebar, whose player buttons are used here.
const SIDEBAR: Vec2 = vec2(107.0, 1058.0);

/// What is known of a file: when it changed when it was read, and when it was taken.
type Dates = Arc<Mutex<HashMap<PathBuf, (u64, u64)>>>;

pub struct Pictures {
    /// The large preview above the list.
    pub preview: bool,
    pub span: rolls::Span,
    /// The folders and albums of the page, while it is grouped by them, and the one that is chosen.
    pub rolls: Vec<(String, Vec<rolls::Roll>)>,
    pub roll: Option<Place>,
    /// That one standing upright, with what it was made for and since when it is there.
    pub stands: (u64, Option<(ImageId, f64)>),
    pub sort: By,
    /// The month that the calendar shows, once the user has chosen one.
    month: Option<(u16, u16)>,
    /// Days with pictures, as in `time / DAY`.
    days: BTreeSet<u64>,
    pub dates: Dates,
    /// What files say about themselves, or nothing yet, and whether that includes when they were taken.
    pub facts: HashMap<PathBuf, Option<(bool, Vec<(&'static str, String)>)>>,
    pub large: HashMap<PathBuf, Shown>,
    pub wanted: shell::Wanted,
    pub news: (mpsc::Sender<Small>, mpsc::Receiver<Small>),
    pub show: Option<Show>,
    /// The picture in the large preview, and the one that slides away, to the right or not, and since when.
    pub turned: (Option<Entry>, Option<(Entry, bool, f64)>),
    /// What the user wrote about the pictures, and the albums.
    pub book: Book,
    pub covers: Vec<Cover>,
    pub making: Option<Making>,
    pub writing: Option<Writing>,
    /// How far the comment is scrolled, while its field is drawn.
    pub view: (f32, f32),
    /// A new picture that is chosen as soon as it is there.
    pub goto: Option<PathBuf>,
    /// Where the window inside of this one is, for the tests.
    #[cfg(test)]
    pub at: Option<Rect>,
    pub edits: Option<edits::Editing>,
    pub import: Option<import::Import>,
}

impl Default for Pictures {
    fn default() -> Self {
        Pictures {
            preview: true,
            span: rolls::Span::Day,
            rolls: Vec::new(),
            roll: None,
            stands: (0, None),
            sort: By::Date,
            month: None,
            days: BTreeSet::new(),
            dates: Default::default(),
            facts: HashMap::new(),
            large: HashMap::new(),
            wanted: Default::default(),
            news: mpsc::channel(),
            show: None,
            turned: Default::default(),
            book: Book::default(),
            covers: Vec::new(),
            making: None,
            writing: None,
            view: Default::default(),
            goto: None,
            #[cfg(test)]
            at: None,
            edits: None,
            import: None,
        }
    }
}

/// The slide show, or one picture that fills the screen.
pub struct Show {
    files: Vec<Entry>,
    pub at: usize,
    before: Option<usize>,
    pub plays: bool,
    turned: f64,
    /// When the pointer was moved, and where it was.
    moved: (f64, Option<Vec2>),
    /// Where the window was.
    was: (RECT, Option<WINDOWPLACEMENT>),
}

impl Show {
    fn turn(&mut self, by: isize, time: f64) {
        self.to((self.at as isize + by).rem_euclid(self.files.len() as isize) as usize, time);
    }

    fn to(&mut self, at: usize, time: f64) {
        if at != self.at {
            (self.before, self.at) = (Some(self.at), at);
        }
        self.turned = time;
    }
}

/// Reads all files that `fits` wants in these folders, now and whenever something changes, until `current` says no. What
/// they say about themselves comes a little later, for each has to be opened: `learn` reads it, and `known` says whether
/// that has been done.
/// shortcut: every window reads this anew, until someone's photos are so many that they wait for it.
pub fn collect(
    roots: Vec<PathBuf>,
    fits: fn(&Entry) -> bool,
    known: impl Fn(&mut Entry) -> bool,
    learn: impl Fn(&Entry) + Sync,
    current: impl Fn() -> bool + Clone + Send + 'static,
    send: impl Fn(Vec<Entry>) -> bool,
) {
    let (to, changes) = mpsc::channel();
    let _ = to.send(());
    for root in roots.clone() {
        let (to, current) = (to.clone(), current.clone());
        std::thread::spawn(move || shell::watch(&root, true, |changed| current() && (!changed || to.send(()).is_ok())));
    }
    drop(to);
    let mut again = false;
    while again || changes.recv().is_ok() {
        while changes.try_recv().is_ok() {}
        again = false;
        let mut all = Vec::new();
        shelf::search(roots.clone(), fits, MANY, |more| {
            all.extend(more);
            current()
        });
        // The newest are often on top, so theirs comes first.
        let mut left: Vec<usize> = (0..all.len()).collect();
        left.sort_by_key(|i| Reverse(all[*i].changed));
        left.retain(|i| !known(&mut all[*i]));
        if !current() || !send(all.clone()) {
            return;
        }
        let mut sent = Instant::now();
        let mut left = left.chunks(64).peekable();
        while let Some(some) = left.next() {
            let next = AtomicUsize::new(0);
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| {
                        // SAFETY: once on this thread.
                        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                        while let Some(i) = some.get(next.fetch_add(1, Ordering::Relaxed)) {
                            learn(&all[*i]);
                        }
                    });
                }
            });
            some.iter().for_each(|i| _ = known(&mut all[*i]));
            if left.peek().is_none() || sent.elapsed().as_millis() > 500 {
                if !current() || !send(all.clone()) {
                    return;
                }
                sent = Instant::now();
            }
            // What was deleted meanwhile must not stay until the end.
            if changes.try_recv().is_ok() {
                again = true;
                break;
            }
        }
    }
}

/// A small triangle that points to the left or right.
pub fn arrow(ui: &mut Ui, c: Vec2, left: bool, color: Color) {
    for n in 0..5 {
        let x = if left { 2.0 - n as f32 } else { n as f32 - 2.0 };
        ui.painter().fill(rect(c.x + x - 0.5, c.y - 4.5 + n as f32, 1.0, 9.0 - 2.0 * n as f32), 0.0, color);
    }
}

/// The black edges with holes that a video has.
pub fn film(ui: &mut Ui, r: Rect) {
    let edge = (r.height() * 0.13).clamp(3.0, 9.0);
    let mut p = ui.painter();
    for y in [r.min.y, r.max.y - edge] {
        p.fill(rect(r.min.x, y, r.width(), edge), 0.0, Color::hex(0x101418));
        let n = (r.width() / edge / 1.1).round().max(1.0);
        for i in 0..n as usize {
            let c = vec2(r.min.x + (i as f32 + 0.5) * r.width() / n, y + edge / 2.0);
            p.fill(Rect::from_center_size(c, Vec2::splat(edge * 0.5)), edge * 0.12, Color::hex(0xDCE4EC));
        }
    }
}

impl Files {
    /// Whether the window shows this page.
    pub(super) fn pictures(&self) -> bool {
        matches!(self.place, Place::Pictures | Place::Shots(_) | Place::Albums(Some(_)))
    }

    /// The pictures of the open album in their order, as far as they fit.
    pub(super) fn arrange_album(&mut self, name: &str) {
        let files = self.pics.book.album(name).map_or(Vec::new(), |a| a.files.clone());
        let fit = shelf::pictures(&self.entries, &self.filter, &self.pics.book);
        let at: HashMap<&PathBuf, usize> = fit.into_iter().map(|i| (&self.entries[i].path, i)).collect();
        let files: Vec<usize> = files.iter().filter_map(|f| at.get(f).copied()).collect();
        self.groups = if files.is_empty() { Vec::new() } else { vec![Group { what: name.into(), files }] };
    }

    /// The days that have pictures, for the calendar.
    pub(super) fn mark_days(&mut self) {
        let inside = self.album().map(|a| self.pics.book.inside(a));
        self.pics.days = self.entries.iter().filter(|e| inside.as_ref().is_none_or(|i| i.contains(&e.path))).map(|e| e.taken / DAY).collect();
    }

    /// Groups them by the day, by the month or by the album.
    pub fn arrange_pictures(&mut self, span: rolls::Span) {
        if self.pics.span != span {
            // What was chosen can't be seen on the other page, and the keys must not do anything to it.
            self.chosen.clear();
            (self.last, self.pics.roll, self.scroll) = (None, None, 0.0);
        }
        self.pics.span = span;
        self.closed.clear();
        self.arrange();
    }

    /// The one that the large preview shows: the last one that was chosen, or else the first.
    pub(super) fn shown(&self) -> Option<usize> {
        self.shown_in(&self.order())
    }

    fn shown_in(&self, order: &[usize]) -> Option<usize> {
        let last = self.last.as_ref().and_then(|p| order.iter().find(|i| self.entries[**i].path == *p));
        last.or(order.first()).copied()
    }

    /// After a picture is gone, the preview goes on with the one that was next to it.
    pub(super) fn keep_place(&mut self, before: Option<usize>) {
        let order = self.order();
        let gone = self.last.as_ref().is_some_and(|p| !order.iter().any(|i| self.entries[*i].path == *p));
        if let (true, Some(at), false) = (gone, before, order.is_empty()) {
            self.last = Some(self.entries[order[at.min(order.len() - 1)]].path.clone());
        }
    }

    /// Chooses the picture before or after the one in the preview.
    pub fn step(&mut self, by: isize) {
        let order = if self.documents() { self.groups.iter().flat_map(|g| g.files.iter().copied()).collect() } else { self.order() };
        let at = self.shown_in(&order).and_then(|i| order.iter().position(|o| *o == i));
        if let Some(to) = at.and_then(|a| order.get(a.checked_add_signed(by)?)) {
            self.choose_only(self.entries[*to].path.clone());
            self.follow = true;
        }
    }

    /// The left column of this page. Returns where it ends.
    pub(super) fn left_of_pictures(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        if self.makes() {
            look::line(ui, "1. Find >", 14.0, Weight::Regular, LIGHT, x + 4.0, y - 2.0);
            return self.find_pictures(ui, x, y + 24.0, acts);
        }
        y = self.tasks_of_pictures(ui, x, y, acts) + 12.0;
        if self.pictures() && let Some(f) = self.unfold(ui, "find ", "pictures", 16.5, x, &mut y) {
            y = self.find_pictures(ui, x, y + 23.0, acts);
            self.folded(ui, f, &mut y);
        }
        y
    }

    /// What narrows down the pictures that are shown. Returns where it ends.
    fn find_pictures(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        let grey = |ui: &mut Ui, text: &str, y: f32| look::line(ui, text, 10.8, Weight::Regular, GREY, x + 4.0, y);
        let filter = self.filter.clone();
        grey(ui, "Containing the words:", y);
        let r = self.field(ui, x, y + 10.0, 130.0);
        let mut text = filter.text.clone();
        self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
        y += 45.0;
        let keywords = self.pics.book.keywords();
        if !keywords.is_empty() {
            grey(ui, "Show all images by:", y);
            y += 17.0;
            let pick = |k: &String| Act::Filter(Filter { keyword: if filter.keyword == **k { String::new() } else { k.clone() }, ..filter.clone() });
            // The one that is chosen is always seen.
            let on = keywords.iter().position(|k| *k == filter.keyword).filter(|i| *i > 2);
            for k in keywords.iter().take(3).chain(on.map(|i| &keywords[i])) {
                if self.words(ui, Id::new(("keyword", k)), "", k, x + 4.0, y, *k == filter.keyword) {
                    acts.push(pick(k));
                }
                y += 17.0;
            }
            if keywords.len() > 3 {
                if self.words(ui, Id::new("more keywords"), "More\u{2026}", "", x + 4.0, y, false) {
                    let items = keywords.iter().map(|k| Item { on: *k == filter.keyword, ..item(k, pick(k)) }).collect();
                    acts.push(Act::Menu(vec2(x + 2.0, y + 9.0), items));
                }
                y += 17.0;
            }
            y += 9.0;
        }
        grey(ui, "Refine by date:", y);
        self.calendar(ui, vec2(x, y + 11.0), acts);
        y += 171.0;
        grey(ui, "Of this file type:", y);
        y += 21.0;
        for (name, kind, from, x) in [("Pictures", Kind::Picture, 324.0, x - 2.0), ("Videos", Kind::Video, 348.0, x + 69.0)] {
            self.old(ui, rect(from, 236.0, 22.0, 22.0), vec2(x, y - 11.0));
            let on = filter.kind == Some(kind);
            if self.words(ui, Id::new(name), "", name, x + 22.0, y, on) {
                acts.push(Act::Filter(Filter { kind: (!on).then_some(kind), ..filter.clone() }));
            }
        }
        if !self.makes() {
            y += 21.0;
            self.album_part(ui, rect(360.0, 0.0, 20.0, 18.0), rect(x - 1.0, y - 9.0, 20.0, 18.0));
            if self.words(ui, Id::new("Albums"), "", "Albums", x + 22.0, y, self.album().is_some()) {
                acts.push(Act::Go(Place::Albums(None)));
            }
        }
        y += 23.0;
        if text != filter.text {
            acts.push(Act::Filter(Filter { text, ..filter }));
        } else if filter != Filter::default() {
            if link(ui, Id::new("everything"), "show ", "everything", x + 4.0, y, false).0 {
                acts.push(Act::Filter(Filter::default()));
            }
            y += 18.0;
        }
        y
    }

    /// What can be done with the pictures.
    fn tasks_of_pictures(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        if let Some(f) = self.unfold(ui, "enjoy ", "pictures", 16.5, x, &mut y) {
            y += 23.0;
            let mut tasks = Vec::new();
            if let Place::Albums(open) = &self.place {
                if let Some(name) = open {
                    tasks.push(("Play ", "this album", 1, Act::Show { plays: true }));
                    tasks.push(("Change ", "this album", 2, Act::Pics(Do::Make(Some(name.clone())))));
                    tasks.push(("Delete ", "this album", 0, Act::Pics(Do::Ask(name.clone()))));
                } else {
                    tasks.push(("Create ", "an Album", 2, Act::Pics(Do::Make(None))));
                }
                tasks.push(("View ", "all pictures", 0, Act::Go(Place::Pictures)));
            } else {
                tasks.push(("View ", "Slide show", 1, Act::Show { plays: true }));
                tasks.push(("Create ", "an Album", 2, Act::Pics(Do::Make(None))));
            }
            if self.pictures() {
                tasks.extend([("Share ", "Pictures", 0, Act::Send), ("Print ", "Pictures", 0, Act::Print)]);
            }
            tasks.push(("Import ", "from a camera", 3, Act::Pics(Do::Import)));
            if let Place::Shots(f) = &self.place {
                tasks.push(("View ", "all pictures", 0, Act::Go(Place::Pictures)));
                tasks.push(("View ", "as folder", 0, Act::Go(Place::Folder(f.clone()))));
            }
            if self.place == Place::Pictures {
                tasks.extend(self.known("my Pictures").map(|p| ("View ", "as folder", 0, Act::Go(Place::Folder(p.clone())))));
            }
            if self.can_undo() {
                tasks.push(("", "Undo", 0, Act::Undo));
            }
            for (light, deep, icon, act) in tasks {
                match icon {
                    1 => self.old(ui, rect(300.0, 236.0, 22.0, 22.0), vec2(x - 2.0, y - 11.0)),
                    2 => self.album_part(ui, rect(360.0, 0.0, 20.0, 18.0), rect(x - 1.0, y - 9.0, 20.0, 18.0)),
                    3 => {
                        if let Some(a) = self.art {
                            look::part(&mut ui.painter(), a[3], OLD, rect(192.0, 232.0, 48.0, 50.0), rect(x - 2.0, y - 10.0, 20.0, 20.8));
                        }
                    }
                    _ => {}
                }
                if self.words(ui, Id::new(("enjoy", light, deep)), light, deep, x + 22.0, y, false) {
                    acts.push(act);
                }
                y += 21.0;
            }
            self.folded(ui, f, &mut y);
        }
        y
    }

    /// A task of this page: grey words, the second part in bold.
    pub(super) fn words(&self, ui: &mut Ui, id: Id, light: &str, deep: &str, x: f32, y: f32, on: bool) -> bool {
        let style = |w| TextStyle::new(10.8).weight(w);
        let (a, b) = (ui.layout_text(light, &style(Weight::Regular)), ui.layout_text(deep, &style(if on { Weight::Bold } else { Weight::Medium })));
        let r = look::press(ui, id, &format!("{light}{deep}"), rect(x - 2.0, y - 9.0, a.size.x + b.size.x + 4.0, 18.0));
        let color = if r.hovered || on { DEEP } else { GREY };
        let top = (y - b.size.y / 2.0).round();
        ui.painter().text(vec2(x, top), &a, color);
        ui.painter().text(vec2(x + a.size.x, top), &b, color);
        ui.focus_ring(r.id, r.rect, 3.0);
        r.clicked
    }

    fn calendar(&mut self, ui: &mut Ui, at: Vec2, acts: &mut Vec<Act>) {
        let today = shelf::now() / DAY;
        let of = |day: u64| {
            let d = shelf::date(day * DAY);
            (d.wYear, d.wMonth)
        };
        let (year, month) = self.pics.month.unwrap_or_else(|| of(self.pics.days.last().map_or(today, |d| (*d).min(today))));
        let b = rect(at.x, at.y, 135.0, 148.0);
        let blue = Color::hex(0x2A5CB8);
        let mut p = ui.painter();
        p.fill(b, 5.0, Color::white(0.45));
        p.gradient(rect(b.min.x, b.min.y, 135.0, 38.0), 5.0, Color::white(0.7), Color::white(0.1), vec2(0.0, 1.0));

        // The year, and the month between its arrows.
        let filter = self.filter.clone();
        let when = |when: When| Act::Filter(Filter { when: if filter.when == when { When::Any } else { when }, ..filter.clone() });
        let l = ui.layout_text(&year.to_string(), &TextStyle::new(11.5).weight(Weight::Bold));
        let y = b.min.y + 12.0;
        let r = look::press(ui, Id::new("calendar year"), &format!("Year {year}"), rect(b.min.x + 10.0, y - 9.0, l.size.x + 8.0, 18.0));
        ui.painter().text(vec2(b.min.x + 14.0, (y - l.size.y / 2.0).round()), &l, if r.hovered { LIGHT } else { DEEP });
        ui.focus_ring(r.id, r.rect, 3.0);
        if r.clicked {
            // The last month with pictures of each year.
            let years: std::collections::BTreeMap<u16, u16> = self.pics.days.iter().map(|d| of(*d)).collect();
            let items = years.iter().rev().map(|(y, m)| Item { on: *y == year, ..item(&y.to_string(), Act::Month(*y, *m)) });
            acts.push(Act::Menu(vec2(r.rect.min.x, r.rect.max.y + 1.0), items.collect()));
        }
        for (label, x, by) in [("Month before", 54.0, -1), ("Next month", 125.0, 1)] {
            let r = look::press(ui, Id::new(label), label, rect(b.min.x + x - 8.0, y - 9.0, 16.0, 18.0));
            arrow(ui, vec2(b.min.x + x, y), by < 0, if r.hovered { LIGHT } else { blue });
            ui.focus_ring(r.id, r.rect, 3.0);
            if r.clicked {
                let (y, m) = shelf::later((year, month), by);
                acts.push(Act::Month(y, m));
            }
        }
        let this = filter.when == When::Month(year, month);
        let l = ui.layout_text(shelf::month(month), &TextStyle::new(11.0).weight(if this { Weight::Bold } else { Weight::Regular }));
        let r = look::press(ui, Id::new("calendar month"), &format!("All of {}", shelf::month(month)), rect(b.min.x + 63.0, y - 9.0, 53.0, 18.0));
        ui.painter().text(vec2((r.rect.center().x - l.size.x / 2.0).round(), (y - l.size.y / 2.0).round()), &l, if r.hovered { LIGHT } else { DEEP });
        ui.focus_ring(r.id, r.rect, 3.0);
        if r.clicked {
            acts.push(when(When::Month(year, month)));
        }

        let first = shelf::day(year, month, 1);
        let next = shelf::later((year, month), 1);
        let count = shelf::day(next.0, next.1, 1) - first;
        // The first day that Windows counts was a Monday.
        let lead = (first + 1) % 7;
        let cell = vec2(19.0, 18.0);
        let top = vec2(b.min.x + 1.0, b.min.y + 39.0);
        for (n, d) in ["S", "M", "T", "W", "T", "F", "S"].into_iter().enumerate() {
            let l = ui.layout_text(d, &TextStyle::new(9.5).weight(Weight::Bold));
            ui.painter().text(vec2((top.x + (n as f32 + 0.5) * cell.x - l.size.x / 2.0).round(), (b.min.y + 30.0 - l.size.y / 2.0).round()), &l, blue);
        }
        for i in 0..42 {
            let c = Rect::from_min_size(top + vec2((i % 7) as f32 * cell.x, (i / 7) as f32 * cell.y), cell - vec2(1.0, 1.0));
            let day = (first + i).wrapping_sub(lead);
            if i < lead || i >= lead + count {
                ui.painter().fill(c, 0.0, Color::white(0.25));
                continue;
            }
            let (has, on) = (self.pics.days.contains(&day), filter.when == When::Day(day));
            let mut color = Color::hex(if day > today { 0xB4BCC8 } else { 0x8A929E });
            let mut hovered = false;
            if has || on {
                let r = look::press(ui, Id::new(("day", i)), &shelf::long(day), c);
                hovered = r.hovered;
                color = if on { Color::WHITE } else { Color::hex(0x8A5A14) };
                ui.focus_ring(r.id, c, 1.0);
                if r.clicked {
                    acts.push(when(When::Day(day)));
                }
            }
            let mut p = ui.painter();
            match (on, has) {
                (true, _) => p.gradient(c, 0.0, Color::hex(0x5AA9EC), Color::hex(0x2F74C8), vec2(0.0, 1.0)),
                (_, true) => p.gradient(c, 0.0, Color::hex(if hovered { 0xFFF0CF } else { 0xFBE6BE }), Color::hex(if hovered { 0xF6D698 } else { 0xEFCB8C }), vec2(0.0, 1.0)),
                _ => p.fill(c, 0.0, Color::white(0.5)),
            }
            let l = ui.layout_text(&(i + 1 - lead).to_string(), &TextStyle::new(9.8).weight(Weight::Medium));
            ui.painter().text(vec2((c.center().x - l.size.x / 2.0).round(), (c.center().y - l.size.y / 2.0).round()), &l, color);
        }
        ui.painter().stroke(b.shrink(0.5), 5.0, 1.0, LIGHT.alpha(0.75));
    }

    pub(super) fn show_month(&mut self, year: u16, month: u16) {
        self.pics.month = Some((year, month));
        // The day or month that was chosen can't be seen any more, unless the new one is chosen as well.
        if matches!(self.filter.when, When::Month(..)) {
            self.pushed.push(Act::Filter(Filter { when: When::Month(year, month), ..self.filter.clone() }));
        }
    }

    /// Draws a file as large as there is room, first from the small version, until the large one is there.
    pub(super) fn large(&mut self, ui: &mut Ui, e: &Entry, room: Rect, level: f32) -> Option<Rect> {
        self.want_large(e, room);
        let small = self.images.get(&e.path).filter(|s| s.real).and_then(|s| s.image);
        let (image, size) = self.pics.large[&e.path].image.or(small)?;
        let r = Rect::from_center_size(room.center(), size * (room.width() / size.x).min(room.height() / size.y));
        ui.painter().image(r, 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::white(level));
        Some(r)
    }

    fn want_large(&mut self, e: &Entry, room: Rect) {
        let points = room.width().max(room.height()) * desk::scale();
        // Windows makes none that are larger.
        let want = [512, 1024, 2560].into_iter().find(|s| *s as f32 >= points).unwrap_or(2560);
        ask(&mut self.pics.large, &self.pics.wanted, &e.path, e.changed, want, self.frame);
    }

    /// The picture above the list, with what is known about it. Returns how high all of it is.
    pub(super) fn large_preview(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>) -> f32 {
        let Some(i) = self.shown() else { return 0.0 };
        let e = self.entries[i].clone();
        let high = (area.height() * 0.42).clamp(110.0, 420.0).min(area.width() * 0.54 * 0.75);
        let room = rect(area.min.x + 7.0, area.min.y + 34.0, (high / 0.75).round(), high.round());
        // As in the video, the one before slides off the next one, and the words come softly.
        let (time, opacity) = (ui.ctx.time, ui.opacity);
        if self.pics.turned.0.as_ref().is_none_or(|b| b.path != e.path) {
            let before = self.pics.turned.0.replace(e.clone());
            let order = self.order();
            let at = |p: &Path| order.iter().position(|o| self.entries[*o].path == *p);
            self.pics.turned.1 = before.filter(|_| !self.still).map(|b| (b.clone(), at(&b.path) > at(&e.path), time));
        }
        let words = moves::ease(self.pics.turned.1.as_ref().map_or(1.0, |t| (time - t.2 - 0.08) / 0.35));
        ui.opacity *= words;
        let l = look::fit(ui, &e.name, &TextStyle::new(16.5), area.width() - 20.0);
        ui.painter().text(vec2(room.min.x, (area.min.y + 20.0 - l.size.y / 2.0).round()), &l, DEEP);

        ui.opacity = opacity;
        ui.painter().shadow(room.translate(vec2(1.0, 2.0)), 0.0, 6.0, Color::black(0.3));
        ui.painter().fill(room, 0.0, Color::hex(0x1B2A3E));
        let drawn = self.large(ui, &e, room.shrink(1.0), 1.0);
        if e.kind == Kind::Video {
            film(ui, drawn.unwrap_or(room));
        }
        self.pics.turned.1.take_if(|t| time > t.2 + 0.5);
        if let Some((old, right, since)) = self.pics.turned.1.clone() {
            let t = ((time - since) / 0.4).min(1.0) as f32;
            let whole = ui.clip;
            ui.clip = Rect { min: room.min - vec2(0.0, 7.0), max: room.max }.intersect(whole);
            let by = vec2(room.width() * moves::ease(t as f64) * if right { 1.0 } else { -1.0 }, -6.0 * (t * 8.0).min(1.0));
            self.large(ui, &old, room.shrink(1.0).translate(by), 1.0 - t);
            ui.clip = whole;
            ui.ctx.request_repaint();
        }
        let r = look::press(ui, Id::new("large preview"), &format!("{} \u{2013} double-click to fill the screen", e.name), room);
        ui.focus_ring(r.id, room, 0.0);
        if r.double_clicked {
            self.choose_only(e.path.clone());
            acts.push(Act::Open);
        } else if r.clicked {
            self.choose_only(e.path.clone());
        }

        // The two buttons of the player in the sidebar.
        let y = room.max.y + 17.0;
        let from = rect(58.0, 554.0, 42.0, 23.0);
        let to = Rect::from_center_size(vec2(room.center().x.round(), y.round() + 0.5), from.size());
        self.player_part(ui, from, to);
        for (label, x, by) in [("Previous", 68.5, -1), ("Next", 88.5, 1)] {
            let b = Rect::from_center_size(vec2(to.min.x + x - 58.0, to.min.y + 11.5), Vec2::splat(15.0));
            let r = look::press(ui, Id::new(label), label, b);
            let level = self.level(ui.ctx, r.id, r.hovered as u8 as f32);
            ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.2) } else { Color::white(0.25 * level) });
            ui.focus_ring(r.id, b, Corner::Capsule);
            if r.clicked {
                self.step(by);
            }
        }

        self.ask_facts(&e.path);
        let known = self.pics.facts.get(&e.path).cloned().flatten();
        let day = |t: u64| shelf::long(t / DAY);
        let said = known.as_ref().is_some_and(|k| k.0);
        let mut lines = vec![(if said { "Taken:" } else { "Changed:" }, day(e.taken)), ("", clock(e.taken)), ("Size:", shelf::size(e.size))];
        lines.extend(known.map_or(Vec::new(), |k| k.1));
        ui.opacity *= words;
        let x = room.max.x + 24.0;
        let end = area.max.x - 6.0;
        let mut y = self.note_fields(ui, &e, x, room.min.y + 8.0, end, acts);
        for (label, value) in lines {
            if y > room.max.y - 24.0 {
                break;
            }
            look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
            let l = look::fit(ui, &value, &TextStyle::new(10.8), (end - x - 72.0).max(20.0));
            ui.painter().text(vec2(x + 72.0, (y - l.size.y / 2.0).round()), &l, NAME);
            y += if label == "Changed:" || label == "Taken:" { 16.0 } else { 20.0 };
        }
        if let Some(folder) = e.path.parent() {
            look::line(ui, "Stored in:", 10.8, Weight::Regular, GREY, x, y);
            let name = look::fit(ui, &self.name_of(folder), &TextStyle::new(10.8).weight(Weight::Medium), (end - x - 94.0).max(20.0));
            let b = rect(x + 70.0, y - 9.0, name.size.x + 24.0, 18.0);
            let r = look::press(ui, Id::new("stored in"), "Open the folder", b);
            self.part(ui, rect(316.0, 119.0, 22.0, 22.0), rect(x + 70.0, y - 9.0, 18.0, 18.0));
            ui.painter().text(vec2(x + 91.0, (y - name.size.y / 2.0).round()), &name, DEEP);
            if r.hovered {
                ui.painter().fill(rect(x + 91.0, y + 7.0, name.size.x, 1.0), 0.0, DEEP.alpha(0.5));
            }
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                acts.push(Act::Go(Place::Folder(folder.into())));
            }
        }
        if e.kind == Kind::Picture && look::button(ui, "edit picture", "Edit", rect(end - 70.0, room.max.y + 6.0, 70.0, 22.0)) {
            acts.push(Act::Pics(Do::Edit));
        }
        ui.opacity = opacity;
        room.max.y + 34.0 - area.min.y
    }

    pub(super) fn ask_facts(&mut self, path: &Path) {
        if self.pics.facts.contains_key(path) {
            return;
        }
        self.pics.facts.insert(path.into(), None);
        let (path, to, waker) = (path.to_path_buf(), self.news.0.clone(), self.waker.clone());
        shell::aside(move || {
            let facts = shell::facts(&path);
            let _ = to.send(News::Facts(path, facts));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    pub(super) fn player_part(&self, ui: &mut Ui, from: Rect, to: Rect) {
        if let Some(a) = self.art {
            look::part(&mut ui.painter(), a[5], SIDEBAR, from, to);
        }
    }

    /// Those of the pictures that are meant which can be printed.
    pub(super) fn to_print(&self) -> Vec<PathBuf> {
        let mut files = self.meant();
        files.retain(|p| Kind::of(&p.to_string_lossy()) == Kind::Picture);
        files
    }

    /// How large the pictures of the list are. The months are for an overview, so theirs are smaller.
    pub(super) fn thumb(&self) -> f32 {
        // Pages are higher than wide, so they need more room.
        let by = if self.documents() { 1.4 } else if self.pictures() && self.pics.span == rolls::Span::Month { 0.6 } else { return self.size };
        (self.size * by).round()
    }

    /// Opens what is chosen: a picture fills the screen, and videos open in their player.
    pub(super) fn open_pictures(&mut self, ctx: &mut Context) {
        match &self.chosen()[..] {
            [one] if Kind::of(&one.to_string_lossy()) == Kind::Picture => self.start_show(ctx, false),
            many => many.iter().for_each(|p| shell::launch(self.hwnd, p)),
        }
    }

    /// Fills the screen with the pictures of the page.
    pub(super) fn start_show(&mut self, ctx: &mut Context, plays: bool) {
        let files = self.files_of_roll();
        if !files.is_empty() {
            return self.show_files(ctx, &files, plays);
        }
        let from = self.shown();
        let order: Vec<usize> = self.order().into_iter().filter(|i| self.entries[*i].kind == Kind::Picture).collect();
        if order.is_empty() {
            return;
        }
        let at = order.iter().position(|i| Some(*i) == from).unwrap_or(0);
        self.fill_screen(ctx, order.into_iter().map(|i| self.entries[i].clone()).collect(), at, plays);
    }

    /// The same with these pictures, wherever they are.
    pub(super) fn show_files(&mut self, ctx: &mut Context, files: &[PathBuf], plays: bool) {
        let read = |p: &PathBuf| self.entries.iter().find(|e| e.path == *p).cloned().or_else(|| Entry::read(p));
        let all: Vec<Entry> = files.iter().filter_map(read).filter(|e| e.kind == Kind::Picture).collect();
        if !all.is_empty() {
            self.fill_screen(ctx, all, 0, plays);
        }
    }

    fn fill_screen(&mut self, ctx: &mut Context, files: Vec<Entry>, at: usize, plays: bool) {
        ctx.set_focus(None);
        self.pics.show = Some(Show {
            files,
            at,
            before: None,
            plays,
            turned: ctx.time,
            moved: (ctx.time, ctx.input.pointer),
            was: window::fill(self.hwnd),
        });
    }

    pub(super) fn end_show(&mut self) {
        if let Some(s) = self.pics.show.take() {
            window::unfill(self.hwnd, s.was);
            if self.pictures() && !self.makes() && !self.by_album() {
                self.choose_only(s.files[s.at].path.clone());
                self.follow = true;
            }
        }
    }

    /// One frame of the slide show, in place of the window.
    pub(super) fn draw_show(&mut self, ctx: &mut Context) {
        let Some(mut s) = self.pics.show.take() else { return };
        let time = ctx.time;
        if ctx.input.pointer != s.moved.1 {
            s.moved = (time, ctx.input.pointer);
        }
        let mut end = false;
        for (key, _) in std::mem::take(&mut ctx.input.keys) {
            match key {
                Key::Escape | Key::Backspace => end = true,
                Key::Right | Key::Down | Key::PageDown | Key::Enter => s.turn(1, time),
                Key::Left | Key::Up | Key::PageUp => s.turn(-1, time),
                Key::Home => s.to(0, time),
                Key::End => s.to(s.files.len() - 1, time),
                Key::Space => (s.plays, s.turned) = (!s.plays, time - FADE),
                _ => {}
            }
        }
        ctx.input.text.clear();
        let ready = self.pics.large.get(&s.files[s.at].path).is_some_and(|l| l.image.is_some());
        if s.plays && time - s.turned > STAY + FADE && (ready || time - s.turned > 3.0 * STAY) {
            s.turn(1, time);
            // SAFETY: a plain call, which keeps the screen on for a while longer.
            unsafe { SetThreadExecutionState(ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED) };
        }

        let screen = ctx.screen;
        region(ctx, "show", screen, |ui| {
            ui.painter().fill(screen, 0.0, Color::BLACK);
            let back = ui.interact(Id::new("picture"), screen, Sense::Click);
            let level = ((time - s.turned) / FADE).clamp(0.0, 1.0) as f32;
            if let Some(b) = s.before.filter(|_| level < 1.0) {
                let e = s.files[b].clone();
                self.large(ui, &e, screen, 1.0 - level);
            }
            let e = s.files[s.at].clone();
            let level = if s.before.is_some() { level } else { 1.0 };
            self.large(ui, &e, screen, level);
            // The next one is made while this one is seen.
            let next = s.files[(s.at + 1) % s.files.len()].clone();
            self.want_large(&next, screen);

            let bar = Rect::from_center_size(vec2(screen.center().x, screen.max.y - 62.0), vec2(330.0, 84.0));
            let over = ui.ctx.input.pointer.is_some_and(|p| bar.contains(p));
            let seen = time - s.moved.0 < 2.5 || over;
            window::pointer(seen);
            if !seen {
                if back.clicked {
                    s.turn(1, time);
                }
                return;
            }
            ui.painter().gradient(bar, 12.0, Color::hex(0x6FA6EE).alpha(0.88), Color::hex(0x3F70BD).alpha(0.88), vec2(0.0, 1.0));
            ui.painter().stroke(bar.shrink(0.5), 12.0, 1.0, Color::white(0.35));
            let text = format!("{} of {}  \u{2013}  {}", s.at + 1, s.files.len(), shelf::long(e.taken / DAY));
            for (text, y, color) in [(&e.name, 15.0, Color::WHITE), (&text, 31.0, Color::white(0.85))] {
                let l = look::fit(ui, text, &TextStyle::new(11.0), bar.width() - 24.0);
                ui.painter().text(vec2((bar.center().x - l.size.x / 2.0).round(), (bar.min.y + y - l.size.y / 2.0).round()), &l, color);
            }
            let at = vec2((bar.center().x - 52.0).round(), bar.min.y + 43.0);
            self.player_part(ui, rect(0.0, 548.0, 107.0, 34.0), rect(at.x, at.y, 107.0, 34.0));
            if s.plays && let Some(a) = self.art {
                ui.painter().image(rect(at.x + 2.0, at.y, 36.0, 36.0), 0.0, a[6], rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
                for x in [16.5, 23.5] {
                    ui.painter().fill(Rect::from_center_size(at + vec2(x, 17.5), vec2(4.0, 11.0)), 0.5, Color::hex(0xF0F0F0));
                }
            }
            let mut pressed = false;
            for (label, x, size) in [(if s.plays { "Pause" } else { "Play" }, 20.0, 24.0), ("Close", 46.5, 15.0), ("Previous", 68.5, 15.0), ("Next", 88.5, 15.0)] {
                let b = Rect::from_center_size(at + vec2(x, 17.5), Vec2::splat(size));
                let r = look::press(ui, Id::new(("show", x as u32)), label, b);
                ui.painter().fill(b, Corner::Capsule, if r.held { Color::black(0.2) } else { Color::white(0.25 * r.hovered as u8 as f32) });
                if r.clicked {
                    pressed = true;
                    match label {
                        "Close" => end = true,
                        "Previous" => s.turn(-1, time),
                        "Next" => s.turn(1, time),
                        _ => (s.plays, s.turned) = (!s.plays, time - FADE),
                    }
                }
            }
            if back.clicked && !pressed && !over {
                s.turn(1, time);
            }
        });
        // Nothing moves between two pictures, so nothing has to be drawn.
        if time - s.turned <= FADE {
            ctx.request_repaint();
        } else if s.plays || time - s.moved.0 < 2.5 {
            ctx.request_repaint_after(Duration::from_secs_f64((s.turned + STAY + FADE - time).clamp(0.05, 0.5)));
        }
        self.pics.show = Some(s);
        if end {
            self.end_show();
            ctx.request_repaint();
        }
    }
}
