//! The page "my Documents" of the file window, after the screen of 2002: the documents in the folder and all folders
//! in it by project, which is the first folder they are in, with the page of one of them on top.

use std::sync::Mutex;

use super::*;
use crate::photos;

/// The kinds that this page shows.
pub const KINDS: [Kind; 3] = [Kind::Document, Kind::Spreadsheet, Kind::Presentation];
/// A page is laid out at this size, and then made smaller.
const PAGE: Vec2 = vec2(330.0, 428.0);
const MARGIN: f32 = 28.0;
const TEXT: f32 = 9.5;
/// What fits on a page: lines, and letters in each.
const LINES: usize = 29;
const WIDE: usize = 56;
/// Smaller than on the other pages, for the words are longer.
const HEAD: f32 = 13.0;
/// The picture `files-documents.png`: the stripes behind the name of the page, one row for each, and the papers. From
/// "newDocs - null" and "docs preview img" of the original demo.
const SHEET: Vec2 = vec2(604.0, 247.0);
const STRIPES: f32 = 103.0;
/// The size of the banner in that demo.
const BANNER: Vec2 = vec2(604.0, 206.0);
/// What people wrote about a document.
const SAID: Color = Color::hex(0xC87A14);

/// The beginning of a file that is only text.
#[derive(Default)]
pub struct Page {
    pub text: String,
    /// How long each line is, from 0 to 1, for pages that are too small to be read.
    pub lines: Vec<f32>,
}

/// With when the file changed when it was read.
pub type Pages = Arc<Mutex<HashMap<PathBuf, (u64, Arc<Page>)>>>;

pub struct Documents {
    pub preview: bool,
    pub group: By,
    pub sort: By,
    pub pages: Pages,
    programs: Option<Vec<(String, String)>>,
    /// How many files a group shows until all of them are asked for.
    pub row: usize,
}

impl Default for Documents {
    fn default() -> Self {
        Documents { preview: true, group: By::Folder, sort: By::Date, pages: Default::default(), programs: None, row: 5 }
    }
}

/// Whether what is in the file can be shown as it is.
pub fn plain(path: &Path) -> bool {
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(ending.as_str(), "txt" | "md" | "log" | "csv" | "tsv" | "tex")
}

pub fn read_page(path: &Path) -> Page {
    use std::io::Read;
    let mut bytes = Vec::new();
    // Reading a file that is only in OneDrive would download it.
    if path.metadata().is_ok_and(|m| !photos::away(&m)) {
        let _ = std::fs::File::open(path).and_then(|f| f.take(6000).read_to_end(&mut bytes));
    }
    page(&bytes)
}

pub fn page(bytes: &[u8]) -> Page {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|b| of([b[0], b[1]])).collect::<Vec<_>>());
    let text = match bytes {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').into(),
    };
    let mut page = Page::default();
    'all: for line in text.lines() {
        let line: String = line.replace('\t', "    ").chars().filter(|c| !c.is_control()).collect();
        let mut row = String::new();
        // A line that is too long goes on in the next one, between words where that is possible.
        for word in line.trim_end().split_inclusive(' ') {
            let mut word: Vec<char> = word.chars().collect();
            while row.chars().count() + word.len() > WIDE {
                if row.trim().is_empty() {
                    row.extend(word.drain(..WIDE.min(word.len())));
                }
                if !page.add(&std::mem::take(&mut row)) {
                    break 'all;
                }
            }
            row.extend(word);
        }
        if !page.add(&row) {
            break;
        }
    }
    if page.text.trim().is_empty() { Page::default() } else { page }
}

impl Page {
    /// Returns whether there is room for more.
    fn add(&mut self, row: &str) -> bool {
        self.text.push_str(row.trim_end());
        self.text.push('\n');
        self.lines.push(row.trim_end().chars().count() as f32 / WIDE as f32);
        self.lines.len() < LINES
    }
}

impl Files {
    pub(super) fn documents(&self) -> bool {
        self.place == Place::Documents
    }

    /// Looks for the programs that open documents here.
    pub(super) fn start_documents(&mut self) {
        if self.docs.programs.is_some() {
            return;
        }
        self.docs.programs = Some(Vec::new());
        let (to, waker) = (self.news.0.clone(), self.waker.clone());
        std::thread::spawn(move || {
            let mut names: Vec<String> = ["docx", "xlsx", "pptx", "pdf", "rtf", "txt"].iter().filter_map(|e| shell::program(e)).collect();
            names.extend(["Word", "Excel", "PowerPoint", "OneNote", "LibreOffice Writer", "LibreOffice Calc", "LibreOffice Impress"].map(String::from));
            let found = apps::ids(&names);
            let _ = to.send(News::Writers(found));
            if let Some(w) = waker {
                w.wake();
            }
        });
    }

    pub(super) fn take_writers(&mut self, all: Vec<(String, String)>) {
        self.docs.programs = Some(all);
    }

    /// The document that the preview shows, if one is chosen.
    fn open_document(&self) -> Option<usize> {
        let one = self.last.as_ref().filter(|p| self.chosen.contains(*p)).or(self.chosen.first())?;
        self.entries.iter().position(|e| e.path == *one)
    }

    /// The left column of this page. Returns where it ends.
    pub(super) fn left_of_documents(&mut self, ui: &mut Ui, x: f32, mut y: f32, acts: &mut Vec<Act>) -> f32 {
        if let Some(f) = self.unfold(ui, "document ", "activities", HEAD, x, &mut y) {
            y += 23.0;
            let mut tasks = vec![("New ", "Document", 0.0, Act::NewDocument)];
            if !self.chosen.is_empty() {
                tasks.extend([
                    ("Open ", "Document", 316.0, Act::Open),
                    ("Print ", "Document", 0.0, Act::Verb("print")),
                    ("E-mail ", "Document", 0.0, Act::Send),
                    ("Copy ", "to\u{2026}", 0.0, Act::To { copy: true }),
                    ("Move ", "to\u{2026}", 0.0, Act::To { copy: false }),
                ]);
            }
            tasks.extend(self.known("my Documents").map(|p| ("View ", "as folder", 0.0, Act::Go(Place::Folder(p.clone())))));
            if self.can_undo() {
                tasks.push(("", "Undo", 0.0, Act::Undo));
            }
            // An empty sheet for the first one.
            let sheet = rect(x + 2.0, y - 7.0, 11.0, 14.0);
            ui.painter().shadow(sheet.translate(vec2(0.5, 1.0)), 0.0, 2.0, Color::black(0.3));
            ui.painter().fill(sheet, 0.0, Color::WHITE);
            ui.painter().stroke(sheet, 0.0, 0.5, Color::hex(0x8FA3BC));
            for n in 0..4 {
                ui.painter().fill(rect(sheet.min.x + 2.0, sheet.min.y + 3.0 + n as f32 * 2.5, if n == 3 { 4.0 } else { 7.0 }, 1.0), 0.0, LIGHT);
            }
            for (light, deep, icon, act) in tasks {
                if icon > 0.0 {
                    self.part(ui, rect(icon, 118.0, 22.0, 24.0), rect(x - 1.0, y - 9.5, 17.4, 19.0));
                }
                if self.words(ui, Id::new(("activity", light)), light, deep, x + 22.0, y, false) {
                    acts.push(act);
                }
                y += 21.0;
            }
            self.folded(ui, f, &mut y);
        }
        y += 12.0;
        if let Some(f) = self.unfold(ui, "find ", "documents", HEAD, x, &mut y) {
            y += 23.0;
            let grey = |ui: &mut Ui, text: &str, y: f32| look::line(ui, text, 10.8, Weight::Regular, GREY, x + 4.0, y);
            let filter = self.filter.clone();
            grey(ui, "Name or folder:", y);
            let r = self.field(ui, x, y + 10.0, 130.0);
            let mut text = filter.text.clone();
            self.edit(ui, "filter", &mut text, "type here", r, 10.8, 0);
            y += 45.0;
            self.choose_kind(ui, x, y, &KINDS, acts);
            y += 46.0;
            self.choose_date(ui, x, y, acts);
            y += 46.0;
            if text != filter.text {
                acts.push(Act::Filter(Filter { text, ..filter }));
            } else if filter != Filter::default() {
                if link(ui, Id::new("everything"), "show ", "everything", x + 4.0, y, false).0 {
                    acts.push(Act::Filter(Filter::default()));
                }
                y += 24.0;
            }
            self.folded(ui, f, &mut y);
        }
        let programs = self.docs.programs.clone().unwrap_or_default();
        if !programs.is_empty() {
            y += 6.0;
            if let Some(f) = self.unfold(ui, "document ", "programs", HEAD, x, &mut y) {
                y += 23.0;
                for (name, id) in programs {
                    // The list of programs of Windows has their icons.
                    let app = PathBuf::from(format!("shell:AppsFolder\\{id}"));
                    self.small(ui, &app, 0, rect(x, y - 8.0, 16.0, 16.0));
                    if self.words(ui, Id::new(("program", &id)), &name, "", x + 22.0, y, false) {
                        acts.push(Act::Music(music::Do::Program(id)));
                    }
                    y += 21.0;
                }
                self.folded(ui, f, &mut y);
            }
        }
        y
    }

    /// Draws a document as a sheet of paper that is as high as `to`, or as its picture if Windows can make one.
    pub(super) fn sheet(&mut self, ui: &mut Ui, e: &Entry, to: Rect) {
        let points = to.height() * desk::scale();
        let want = [32, 48, 96, 256].into_iter().find(|s| *s as f32 >= points).unwrap_or(256);
        ask(&mut self.images, &self.wanted, &e.path, e.changed, want, self.frame);
        let (real, icon) = { let s = &self.images[&e.path]; (s.real, s.image) };
        if real {
            // Only the preview is larger than what Windows makes for lists.
            if points > 256.0 {
                self.large(ui, e, to, 1.0);
            } else {
                self.small(ui, &e.path, e.changed, to);
            }
            return;
        }
        let r = Rect::from_center_size(to.center(), vec2((to.height() * PAGE.x / PAGE.y).round(), to.height()));
        let scale = r.height() / PAGE.y;
        let page = self.docs.pages.lock().unwrap().get(&e.path).map(|p| p.1.clone()).filter(|p| !p.lines.is_empty());
        let mut p = ui.painter();
        // The sheets below it.
        for n in if page.as_ref().is_some_and(|p| p.lines.len() < LINES) { 0..0 } else { 1..3 }.rev() {
            let by = n as f32 * (3.0 * scale * 2.6).max(1.5);
            let below = Rect { min: r.min + vec2(by, -by), max: r.max + vec2(by, -by) };
            p.shadow(below.translate(vec2(1.0, 1.0)), 0.0, 3.0, Color::black(0.12));
            p.fill(below, 0.0, Color::hex(0xF4F7FB));
            p.stroke(below, 0.0, 0.5, Color::hex(0x8FA3BC));
        }
        p.shadow(r.translate(vec2(1.0, 2.0)), 0.0, 5.0, Color::black(0.28));
        p.fill(r, 0.0, Color::WHITE);
        p.stroke(r, 0.0, 0.5, Color::hex(0x8FA3BC));
        let inside = r.shrink(MARGIN * scale);
        let pitch = inside.height() / LINES as f32;
        match &page {
            Some(page) if TEXT * scale < 3.2 => {
                for (n, l) in page.lines.iter().enumerate().filter(|l| *l.1 > 0.0) {
                    p.fill(rect(inside.min.x, inside.min.y + n as f32 * pitch, inside.width() * l, pitch * 0.45), 0.0, Color::hex(0x5A6573).alpha(0.62));
                }
            }
            Some(page) => {
                for (n, line) in page.text.lines().enumerate().filter(|l| !l.1.is_empty()) {
                    let l = ui.layout_text(line, &TextStyle::new(TEXT));
                    let at = vec2(inside.min.x, inside.min.y + n as f32 * pitch);
                    // Capitals and other wide letters.
                    let fits = (inside.width() / (l.size.x * scale)).min(1.0);
                    ui.painter().text_scaled(at, &l, Color::hex(0x333A44), scale * fits, at);
                }
            }
            None => {}
        }
        // Of a page that can't be shown, at least what it is.
        if page.is_some() {
            return;
        }
        if let Some((image, _)) = icon {
            let c = r.center() - vec2(0.0, r.height() * 0.08);
            ui.painter().image(Rect::from_center_size(c, Vec2::splat((r.width() * 0.5).round())), 0.0, image, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        }
        let ending = e.path.extension().unwrap_or_default().to_string_lossy().to_uppercase();
        let l = look::fit(ui, &ending, &TextStyle::new((r.height() * 0.11).max(6.0)).weight(Weight::Medium), r.width() - 4.0);
        ui.painter().text(vec2(r.center().x - l.size.x / 2.0, r.max.y - r.height() * 0.24), &l, GREY);
    }

    /// The document that is chosen, or the name of the page, above the list. Returns how high it is.
    pub(super) fn top_of_documents(&mut self, ui: &mut Ui, area: Rect) -> f32 {
        let high = (area.height() * 0.32).clamp(110.0, 230.0).round();
        let all = rect(area.min.x, area.min.y, area.width(), high + 22.0);
        let Some(i) = self.open_document() else {
            self.name_of_page(ui, all);
            return all.height();
        };
        let e = self.entries[i].clone();
        for (left, x) in [(true, 9.0), (false, 27.0)] {
            let b = Rect::from_center_size(area.min + vec2(x, 20.0), Vec2::splat(18.0));
            let label = if left { "Previous" } else { "Next" };
            let r = look::press(ui, Id::new(label), label, b);
            pictures::arrow(ui, b.center(), left, if r.hovered { DEEP } else { LIGHT });
            ui.focus_ring(r.id, b, 3.0);
            if r.clicked {
                self.step(if left { -1 } else { 1 });
            }
        }
        // The one before is gone at once, and this one comes softly.
        ui.opacity *= self.fresh(ui.ctx, Id::new("document"), &e.path);
        let paper = high - 26.0;
        let wide = (paper * 0.95).round();
        let to = rect(area.min.x + 44.0, area.min.y + 18.0, wide, paper);
        self.sheet(ui, &e, to);
        // It stands on something that shines.
        let below = Rect::from_center_size(vec2(to.center().x, to.max.y + 12.0), vec2(paper * PAGE.x / PAGE.y, 18.0));
        ui.painter().gradient(below, 0.0, Color::hex(0x9FB4CF).alpha(0.28), Color::hex(0x9FB4CF).alpha(0.0), vec2(0.0, 1.0));

        let x = to.max.x + 26.0;
        let room = area.max.x - 8.0 - x;
        if room < 60.0 {
            return all.height();
        }
        let l = look::fit(ui, e.path.file_stem().map(|s| s.to_string_lossy()).as_deref().unwrap_or(&e.name), &TextStyle::new(17.0), room);
        ui.painter().text(vec2(x, (area.min.y + 24.0 - l.size.y / 2.0).round()), &l, NAME);
        let l = look::fit(ui, &shell::type_name(&e.name, false), &TextStyle::new(10.8), room);
        ui.painter().text(vec2(x, (area.min.y + 43.0 - l.size.y / 2.0).round()), &l, GREY);
        self.ask_facts(&e.path);
        let facts = self.pics.facts.get(&e.path).cloned().flatten().map_or(Vec::new(), |f| f.1);
        let mut lines = vec![("Size:", shelf::size(e.size)), ("Changed:", format!("{} {}", shelf::long(e.changed / shelf::DAY), clock(e.changed)))];
        lines.extend(facts);
        if let Some(root) = self.known("my Documents") {
            let folder = e.path.parent().and_then(|p| p.strip_prefix(root).ok()).map(|p| p.to_string_lossy().replace('\\', " \u{25b8} ")).unwrap_or_default();
            lines.push(("Stored in:", if folder.is_empty() { "my Documents".into() } else { folder }));
        }
        let mut y = area.min.y + 68.0;
        for (label, value) in lines {
            if y > all.max.y - 14.0 {
                break;
            }
            look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
            let l = look::fit(ui, &value, &TextStyle::new(10.8), (room - 72.0).max(20.0));
            let said = matches!(label, "Author:" | "Comments:" | "Keywords:");
            ui.painter().text(vec2(x + 72.0, (y - l.size.y / 2.0).round()), &l, if said { SAID } else { NAME });
            y += 19.0;
        }
        all.height()
    }

    /// The banner of 2002, as long as nothing is chosen.
    fn name_of_page(&mut self, ui: &mut Ui, area: Rect) {
        let Some(art) = self.art.map(|a| a[9]) else { return };
        let s = (area.height() / BANNER.y).min(area.width() / BANNER.x);
        let o = vec2((area.center().x - BANNER.x * s / 2.0).round(), area.min.y);
        // The picture has one row for each stripe. They are drawn one by one, so that they stay sharp in every size.
        let rows = (BANNER.y * s / 2.0) as usize;
        for n in 0..rows {
            let v = 0.5 + n as f32 / rows as f32 * (STRIPES - 1.0);
            look::part(&mut ui.painter(), art, SHEET, rect(0.0, v, BANNER.x, 0.0), rect(o.x, o.y + n as f32 * 2.0, BANNER.x * s, 1.0));
        }
        look::part(&mut ui.painter(), art, SHEET, rect(0.0, STRIPES + 3.0, 223.0, 141.0), rect(o.x + 2.0 * s, o.y + 34.0 * s, 212.0 * s, 134.0 * s));
        let x = o.x + 228.0 * s;
        let blue = Color::hex(0x2163BC);
        look::line(ui, "Windows", 12.5 * s, Weight::Regular, blue, x, o.y + 50.0 * s);
        let style = TextStyle::new(37.0 * s);
        let (a, b) = (ui.layout_text("my ", &style), ui.layout_text("Documents", &style));
        let at = vec2(x + 6.0 * s, (o.y + 76.0 * s - a.size.y / 2.0).round());
        ui.painter().text(at, &a, LIGHT);
        ui.painter().text(at + vec2(a.size.x, 0.0), &b, blue);
        let n = self.entries.len();
        if n > 0 {
            let words = format!("{n} {}", if n == 1 { "document" } else { "documents" });
            look::line(ui, &words, 11.5, Weight::Regular, GREY, at.x + a.size.x + 2.0, o.y + 112.0 * s);
        }
    }

    /// Makes an empty text in my Documents, which then gets its name.
    pub(super) fn new_document(&mut self) {
        let Some(folder) = self.known("my Documents").cloned() else { return };
        if self.filter != Filter::default() {
            // It would not be seen.
            self.pushed.push(Act::Filter(Filter::default()));
        }
        let name = shelf::free_name(&folder, "New Document", ".txt");
        self.work(Job::MakeFile(folder, name));
    }
}
