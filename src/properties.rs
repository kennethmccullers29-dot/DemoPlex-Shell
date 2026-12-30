//! "File Properties", after the window of 2002: the file stands there as a leaning sheet with its reflection, and beside
//! it is what is known about it. What is orange can be written: it is kept in the file if Windows knows how, and else in
//! `notes`. Security, versions and the like stay with the window of Windows, which is one click away.

use std::ffi::OsString;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use rust_glass::WindowIcon;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::text_edit::TextEdit;
use rust_glass::winit::window::Window as Host;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::{SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY};
use windows::core::HSTRING;

use crate::picture::{self, Picture};
use crate::shelf::{self, Kind};
use crate::tiles::FRAME;
use crate::window::{self, FAR, LIGHT, NEAR, PARTS, PARTS_SIZE};
use crate::{files, look, notes, photos, piece, shell};

const TITLE: &str = "File Properties";
pub const SIZE: Vec2 = vec2(706.0, 416.0);
const DEEP: Color = Color::hex(0x13529D);
const GREY: Color = Color::hex(0x666666);
const NAME: Color = Color::hex(0x225D91);
const SAID: Color = Color::hex(0xC87A14);
const RED: Color = Color::hex(0xB03A2E);
/// The place of the picture, which has two pixels for each point.
const SHEET: Vec2 = vec2(226.0, 280.0);
/// More of them would not fit into the start of a program.
const MOST: usize = 50;

/// Something that can be written about a file.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Field {
    Name,
    Title,
    Author,
    Artist,
    Album,
    Keywords,
    Comments,
}

impl Field {
    fn label(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::Title => "Title:",
            Field::Author => "Author:",
            Field::Artist => "Artist:",
            Field::Album => "Album:",
            Field::Keywords => "Keywords:",
            Field::Comments => "Comments:",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Field::Name => "",
            Field::Title => "<Click to add a title>",
            Field::Author => "<Click to add the author>",
            Field::Artist => "<Click to add the artist>",
            Field::Album => "<Click to add the album>",
            Field::Keywords => "<Click to add keywords>",
            Field::Comments => "<Click to add comments>",
        }
    }

    /// What Windows calls it, and whether it can be several, with ";" between them.
    fn key(self) -> Option<(PROPERTYKEY, bool)> {
        Some(match self {
            Field::Name => return None,
            Field::Title => (PKEY_Title, false),
            Field::Author => (PKEY_Author, true),
            Field::Artist => (PKEY_Music_Artist, true),
            Field::Album => (PKEY_Music_AlbumTitle, false),
            Field::Keywords => (PKEY_Keywords, true),
            Field::Comments => (PKEY_Comment, false),
        })
    }
}

/// What can be changed.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Draft {
    /// The name comes first, without the ending.
    pub words: Vec<(Field, String)>,
    pub read_only: bool,
    pub hidden: bool,
}

pub struct Known {
    pub kept: Draft,
    /// Whether the words are kept in the file itself.
    inside: bool,
    /// Lines that only say something.
    pub lines: Vec<(&'static str, String)>,
    folder: bool,
    picture: Option<Picture>,
}

/// The name without its ending, and the ending with its point.
fn halves(path: &Path, folder: bool) -> (String, String) {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
    match name.rfind('.').filter(|i| *i > 0 && !folder) {
        Some(i) => (name[..i].into(), name[i..].into()),
        None => (name, String::new()),
    }
}

/// Reads all about a file but its picture. This may take a while.
pub fn know(path: &Path) -> std::io::Result<Known> {
    let meta = path.metadata()?;
    let (folder, away) = (meta.is_dir(), photos::away(&meta));
    let (stem, ending) = halves(path, folder);
    let kind = if folder { Kind::Folder } else { Kind::of(&path.to_string_lossy()) };
    let mut lines = Vec::new();
    let mut kept = Draft { words: vec![(Field::Name, stem)], read_only: !folder && meta.file_attributes() & FILE_ATTRIBUTE_READONLY.0 != 0, hidden: meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0 };
    let facts = if folder { Vec::new() } else { shell::facts(path).1 };
    let known = |label: &str| facts.iter().find(|f| f.0 == label).map(|f| f.1.clone());
    if !folder {
        let bytes = shelf::size(meta.len());
        lines.push(("Size:", known("Pages:").map_or(bytes.clone(), |p| format!("{p} {} - {bytes}", if p == "1" { "page" } else { "pages" }))));
    }
    lines.extend(facts.iter().filter(|f| matches!(f.0, "Dimensions:" | "Length:" | "Camera:")).cloned());
    for (label, time) in [("Created:", meta.creation_time()), ("Changed:", meta.last_write_time())] {
        let time = shelf::local(time);
        lines.push((label, format!("{} {}", shelf::long(time / shelf::DAY), files::clock(time))));
    }
    if ending.eq_ignore_ascii_case(".lnk") {
        lines.extend(shell::linked(path).map(|t| ("Goes to:", t.display().to_string())));
    } else if kind == Kind::Program {
        lines.extend(shell::words_in(path, &[PKEY_FileVersion]).pop().filter(|v| !v.is_empty()).map(|v| ("Version:", v)));
    } else if ending.len() > 1 {
        lines.extend(shell::program(&ending[1..]).map(|p| ("Opens with:", p)));
    }
    // Pictures and videos have their words in the book, as on their page.
    let ours = folder || away || matches!(kind, Kind::Picture | Kind::Video);
    // A protected file can't be asked, but the user may take the protection away here.
    let knows = || (kind == Kind::Music || files::documents::KINDS.contains(&kind)) && shell::looks_into(&ending);
    let inside = !ours && if kept.read_only { knows() } else { shell::keeps_words(path) };
    let note = notes::load().and_then(|b| b.notes.get(path).cloned()).unwrap_or_default();
    if inside {
        let fields = match kind {
            Kind::Music => [Field::Title, Field::Artist, Field::Album, Field::Comments],
            _ => [Field::Title, Field::Author, Field::Keywords, Field::Comments],
        };
        let values = shell::words_in(path, &fields.map(|f| f.key().unwrap().0));
        kept.words.extend(fields.into_iter().zip(values));
    } else {
        if matches!(kind, Kind::Picture | Kind::Video) {
            kept.words.push((Field::Keywords, note.keywords.join(", ")));
        }
        // The field has one line.
        kept.words.push((Field::Comments, note.comment.clone()));
    }
    Ok(Known { kept, inside, lines, folder, picture: None })
}

/// Writes what is new, and returns where the file is then.
pub fn keep(h: isize, path: &Path, known: &Known, new: &Draft) -> Result<PathBuf, String> {
    let old = &known.kept;
    let changed: Vec<_> = new.words.iter().filter(|w| !old.words.contains(w)).collect();
    let name = changed.iter().find(|w| w.0 == Field::Name).map(|w| w.1.trim());
    if name.is_some_and(|n| !shelf::allowed(n)) {
        return Err("A name can't be empty or have one of these: \\ / : * ? \" < > |".into());
    }
    let mark = |on: bool, flag: FILE_FLAGS_AND_ATTRIBUTES| -> Result<(), String> {
        let was = path.metadata().map_err(|e| e.to_string())?.file_attributes();
        let now = if on { was | flag.0 } else { was & !flag.0 };
        // SAFETY: the path lives until the call returns.
        unsafe { SetFileAttributesW(&HSTRING::from(path), FILE_FLAGS_AND_ATTRIBUTES(now)) }.map_err(|e| format!("Windows can't change that: {}", e.message()))
    };
    // A file that was protected has to be free first, and one that will be comes last.
    if old.read_only && !new.read_only {
        mark(false, FILE_ATTRIBUTE_READONLY)?;
    }
    let words: Vec<_> = changed.iter().filter_map(|w| w.0.key().map(|k| (k.0, k.1, w.1.trim()))).collect();
    if !words.is_empty() && known.inside {
        shell::put_words(path, &words).map_err(|e| format!("The file can't be changed. Is it open in a program? ({})", e.message()))?;
    } else if !words.is_empty() {
        notes::edit(|b| {
            let mut note = b.notes.get(path).cloned().unwrap_or_default();
            for (field, text) in &changed {
                match field {
                    Field::Keywords => note.keywords = notes::words(text),
                    Field::Comments => note.comment = text.trim().into(),
                    _ => {}
                }
            }
            b.set(path, note);
        })
        .map_err(|e| format!("Your words can't be kept: {e}"))?;
    }
    if old.hidden != new.hidden {
        mark(new.hidden, FILE_ATTRIBUTE_HIDDEN)?;
    }
    if !old.read_only && new.read_only {
        mark(true, FILE_ATTRIBUTE_READONLY)?;
    }
    let Some(name) = name else { return Ok(path.into()) };
    let (name, past) = (format!("{name}{}", halves(path, known.folder).1), shell::Past::default());
    shell::work(h, &shell::Job::Rename(path.into(), name), &past).map_err(|e| format!("The name can't be changed: {}", e.message()))?;
    let now = past.lock().unwrap().pop().and_then(|mut d| d.pop()).map(|b| b.now);
    // Without a word from Windows, the user has said no to it.
    now.ok_or("The name was not changed.".into())
}

/// What is in a folder: its size, and how many files and folders. Tells how far it is.
fn count(root: &Path, stop: &AtomicBool, mut tell: impl FnMut((u64, usize, usize), bool)) {
    let (mut to_do, mut all, mut told) = (vec![root.to_path_buf()], (0, 0, 0), std::time::Instant::now());
    while let Some(folder) = to_do.pop() {
        for e in folder.read_dir().into_iter().flatten().flatten() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            // A link to another place is not in here.
            match e.metadata() {
                Ok(m) if m.is_symlink() => {}
                Ok(m) if m.is_dir() => {
                    all.2 += 1;
                    to_do.push(e.path());
                }
                Ok(m) => (all.0, all.1) = (all.0 + m.len(), all.1 + 1),
                Err(_) => {}
            }
        }
        if told.elapsed().as_millis() > 200 {
            told = std::time::Instant::now();
            tell(all, false);
        }
    }
    tell(all, true);
}

/// Where a point of the unit square goes in a four-sided shape, given by its corners from the top left one clockwise,
/// turned around: from the point in the shape back to the square.
fn back(q: [Vec2; 4]) -> impl Fn(Vec2) -> Vec2 {
    let (d1, d2, s) = (q[1] - q[2], q[3] - q[2], q[0] - q[1] + q[2] - q[3]);
    let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
    let (g, h) = (cross(s, d2) / cross(d1, d2), cross(d1, s) / cross(d1, d2));
    let (a, b) = (q[1] - q[0] + q[1] * g, q[3] - q[0] + q[3] * h);
    let c = q[0];
    // The other way round, each row is the cross product of two columns.
    let u = [b.y - c.y * h, c.x * h - b.x, b.x * c.y - c.x * b.y];
    let v = [c.y * g - a.y, a.x - c.x * g, c.x * a.y - a.x * c.y];
    let w = [a.y * h - b.y * g, b.x * g - a.x * h, a.x * b.y - b.x * a.y];
    let row = |r: &[f32; 3], p: Vec2| r[0] * p.x + r[1] * p.y + r[2];
    move |p| vec2(row(&u, p), row(&v, p)) * (1.0 / row(&w, p))
}

/// Draws `p` into this shape. `level` says how strong it is there, from the place in the picture.
fn lay(to: &mut Picture, p: &Picture, shape: [Vec2; 4], level: impl Fn(Vec2) -> f32) {
    let back = back(shape);
    let (w, h) = (p.width as i32, p.height as i32);
    for y in 0..to.height as i32 {
        for x in 0..to.width as i32 {
            let at = back(vec2(x as f32 + 0.5, y as f32 + 0.5));
            if !(-0.02..1.02).contains(&at.x) || !(-0.02..1.02).contains(&at.y) {
                continue;
            }
            // Mixes the four nearest pixels by their opacity.
            let (sx, sy) = (at.x * w as f32 - 0.5, at.y * h as f32 - 0.5);
            let mut sum = [0f32; 4];
            for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (sx.floor() as i32 + ox, sy.floor() as i32 + oy);
                if px < 0 || py < 0 || px >= w || py >= h {
                    continue;
                }
                let part = (1.0 - (sx - px as f32).abs()) * (1.0 - (sy - py as f32).abs());
                let c = &p.rgba[((py * w + px) * 4) as usize..][..4];
                let a = part * c[3] as f32 / 255.0;
                (0..3).for_each(|i| sum[i] += a * c[i] as f32);
                sum[3] += a;
            }
            let level = level(at).clamp(0.0, 1.0);
            let c = &mut to.rgba[((y * to.width as i32 + x) * 4) as usize..][..4];
            let (new, was) = (sum[3] * level, c[3] as f32 / 255.0);
            let all = new + was * (1.0 - new);
            if all > 0.0 {
                (0..3).for_each(|i| c[i] = ((sum[i] * level + c[i] as f32 * was * (1.0 - new)) / all).round() as u8);
                c[3] = (all * 255.0).round() as u8;
            }
        }
    }
}

/// The part of a picture that isn't empty.
fn seen(p: &Picture) -> Picture {
    let on = |x: u32, y: u32| p.rgba[((y * p.width + x) * 4 + 3) as usize] > 24;
    let across: Vec<u32> = (0..p.width).filter(|x| (0..p.height).any(|y| on(*x, y))).collect();
    let down: Vec<u32> = (0..p.height).filter(|y| (0..p.width).any(|x| on(x, *y))).collect();
    let (Some(x), Some(y)) = (across.first().zip(across.last()), down.first().zip(down.last())) else { return p.clone() };
    let (w, h) = (x.1 - x.0 + 1, y.1 - y.0 + 1);
    p.part([*x.0, *y.0, w, h], w, h)
}

/// The sheet of 2002: it leans back a little and shines on the floor. Behind a page with words are the same words, large.
pub fn standing(p: &Picture, page: bool, icon: bool) -> Picture {
    let (w, h) = (SHEET.x * 2.0, SHEET.y * 2.0);
    let mut to = Picture { width: w as u32, height: h as u32, rgba: vec![0; (w * h * 4.0) as usize] };
    let (room, floor) = if icon { (vec2(210.0, 210.0), 360.0) } else { (vec2(300.0, 360.0), 440.0) };
    // Icons have nothing at their edges, and would float above the floor.
    let p = &seen(p);
    let s = (room.x / p.width as f32).min(room.y / p.height as f32);
    let size = vec2(p.width as f32, p.height as f32) * s;
    let p = &if s < 1.0 { p.part([0, 0, p.width, p.height], (size.x as u32).max(1), (size.y as u32).max(1)) } else { p.clone() };
    // From the middle of its lower edge, with the right side further away.
    let (x, y) = (if page { 262.0 } else { w / 2.0 }, floor);
    let at = |dx: f32, dy: f32| vec2(x + dx * size.x, y + dy * size.y);
    let shape = [at(-0.49, -0.98), at(0.47, -1.0), at(0.49, -0.035), at(-0.46, 0.0)];
    if page {
        let turned = |x: f32, y: f32| {
            let (sin, cos) = (-13f32).to_radians().sin_cos();
            vec2(w * 0.40 + x * cos - y * sin, h * 0.50 + x * sin + y * cos)
        };
        // Its upper left part, three times as large, and softer at the edges.
        let part = p.part([p.width / 14, p.height / 14, p.width * 6 / 10, p.height * 6 / 10], p.width * 6 / 10, p.height * 6 / 10);
        let half = vec2(270.0, 270.0 * part.height as f32 / part.width as f32);
        let level = |v: Vec2| 0.26 * [v.x, 1.0 - v.x, v.y, 1.0 - v.y].map(|e| (e / 0.22).min(1.0)).iter().product::<f32>();
        // The paper itself is not to be seen, only what is dark on it.
        let mut ink = part;
        for c in ink.rgba.chunks_exact_mut(4) {
            let dark = 255 - c[..3].iter().map(|v| *v as u32).sum::<u32>() / 3;
            c.copy_from_slice(&[0x3A, 0x4A, 0x60, (dark * c[3] as u32 / 255) as u8]);
        }
        lay(&mut to, &ink, [turned(-half.x, -half.y), turned(half.x, -half.y), turned(half.x, half.y), turned(-half.x, half.y)], level);
    }
    // Below, it is upside down.
    let below = |v: Vec2, d: f32| vec2(v.x + d * 0.03 * size.x, v.y + d * size.y * 0.96);
    lay(&mut to, p, [below(shape[3], 1.0), below(shape[2], 1.0), shape[2], shape[3]], |v| 0.34 * ((v.y - 0.72) / 0.28).max(0.0));
    if !icon {
        let dark = Picture { width: 1, height: 1, rgba: vec![0x10, 0x20, 0x40, 255] };
        for n in 1..=9 {
            let n = n as f32 * 1.6;
            lay(&mut to, &dark, shape.map(|v| vec2(x + (v.x - x) * (1.0 + n / size.x) + 2.0, v.y + if v.y < y - size.y / 2.0 { 1.0 - n / 2.0 } else { n / 2.0 })), |_| 0.026);
        }
    }
    lay(&mut to, p, shape, |_| 1.0);
    to
}

/// Whether this window can show these files, and not only Windows.
pub fn ours(all: &[PathBuf]) -> bool {
    (1..=MOST).contains(&all.len()) && all.iter().all(|p| p.is_absolute() && p.parent().is_some() && p.exists())
}

/// Opens the window for these files, or that of Windows for what isn't a file, such as a drive.
pub fn show(h: isize, all: &[PathBuf]) -> windows::core::Result<()> {
    if !ours(all) {
        return shell::verb(h, all, "properties");
    }
    let _ = start(all);
    Ok(())
}

pub fn start(all: &[PathBuf]) -> Option<std::process::Child> {
    let mut with: Vec<OsString> = vec!["properties".into()];
    with.extend(all.iter().map(Into::into));
    files::start(&with)
}

enum News {
    Known(usize, std::io::Result<Known>),
    Counted(usize, (u64, usize, usize), bool),
    Kept(Vec<(usize, PathBuf)>, Option<(usize, String)>),
}

struct One {
    path: PathBuf,
    asked: bool,
    known: Option<Known>,
    draft: Draft,
    image: Option<ImageId>,
    count: Option<((u64, usize, usize), bool)>,
}

pub struct Properties {
    all: Vec<One>,
    now: usize,
    error: Option<String>,
    /// Being written, and whether the window closes after that.
    busy: Option<bool>,
    news: (Sender<News>, Receiver<News>),
    stop: Arc<AtomicBool>,
    art: Option<[ImageId; 2]>,
    hwnd: isize,
}

pub fn run(files: Vec<PathBuf>) -> Result<(), String> {
    // SAFETY: once, before anything of COM is used on this thread.
    let _ = unsafe { OleInitialize(None) };
    let icon = files.first().and_then(|f| picture::from_path(f, 32, SIIGBF_ICONONLY)).map(|p| WindowIcon { width: p.width, height: p.height, rgba: p.rgba });
    let title = files.first().map_or(TITLE.into(), |f| format!("{} - {TITLE}", f.file_name().unwrap_or_default().to_string_lossy()));
    rust_glass::run(Options { size: (SIZE.x, SIZE.y), min_size: (SIZE.x, SIZE.y), icon, ..piece::options(&title) }, Properties::new(files))
}

impl Properties {
    pub fn new(files: Vec<PathBuf>) -> Properties {
        let one = |path| One { path, asked: false, known: None, draft: Draft::default(), image: None, count: None };
        Properties { all: files.into_iter().map(one).collect(), now: 0, error: None, busy: None, news: channel(), stop: Default::default(), art: None, hwnd: 0 }
    }

    #[cfg(test)]
    pub fn is_known(&self) -> bool {
        self.all[self.now].known.is_some()
    }

    fn ask(&mut self, ctx: &Context) {
        let (i, one) = (self.now, &mut self.all[self.now]);
        if std::mem::replace(&mut one.asked, true) {
            return;
        }
        let (path, to, waker, stop) = (one.path.clone(), self.news.0.clone(), ctx.waker(), self.stop.clone());
        shell::aside(move || {
            let tell = |n: News| {
                let _ = to.send(n);
                waker.iter().for_each(|w| w.wake());
            };
            let known = know(&path).map(|mut k| {
                let text = (!k.folder && files::documents::plain(&path)).then(|| files::documents::read_page(&path)).filter(|p| !p.lines.is_empty());
                let small = match text {
                    Some(t) => picture::paper(&t.text),
                    None if k.folder => None,
                    None => picture::from_path(&path, 512, SIIGBF_THUMBNAILONLY),
                };
                let kind = Kind::of(&path.to_string_lossy());
                let page = matches!(kind, Kind::Document | Kind::Spreadsheet | Kind::Other);
                k.picture = match small {
                    Some(p) => Some(standing(&p, page, false)),
                    None => picture::from_path(&path, 256, SIIGBF_ICONONLY).map(|p| standing(&p, false, true)),
                };
                k
            });
            let folder = known.as_ref().is_ok_and(|k| k.folder);
            tell(News::Known(i, known));
            if folder {
                count(&path, &stop, |all, done| tell(News::Counted(i, all, done)));
            }
        });
    }

    fn hear(&mut self, ctx: &mut Context) {
        while let Ok(news) = self.news.1.try_recv() {
            match news {
                News::Known(i, Ok(mut k)) => {
                    let one = &mut self.all[i];
                    if let Some(old) = std::mem::replace(&mut one.image, k.picture.take().map(|p| p.upload(ctx))) {
                        ctx.remove_image(old);
                    }
                    one.draft = k.kept.clone();
                    one.known = Some(k);
                }
                News::Known(i, Err(e)) => {
                    if i == self.now {
                        self.error = Some(format!("This can't be read: {e}"));
                    }
                }
                News::Counted(i, all, done) => self.all[i].count = Some((all, done)),
                News::Kept(done, wrong) => {
                    let closes = self.busy.take() == Some(true);
                    for (i, path) in done {
                        let one = &mut self.all[i];
                        // What is there now is what the file says.
                        (one.path, one.asked) = (path, false);
                        if let Some(k) = &mut one.known {
                            k.kept = one.draft.clone();
                        }
                    }
                    match wrong {
                        Some((i, e)) => {
                            self.now = i;
                            self.error = Some(e);
                            window::ask(self.hwnd);
                        }
                        None if closes => _ = window::close(ctx, self.hwnd),
                        None => {}
                    }
                }
            }
        }
    }

    fn is_new(&self) -> bool {
        self.all.iter().any(|o| o.known.as_ref().is_some_and(|k| k.kept != o.draft))
    }

    /// Writes what is new about all of the files.
    fn apply(&mut self, ctx: &Context, closes: bool) {
        self.error = None;
        // What is known goes along, and comes back with the news about the file.
        let jobs: Vec<_> = self.all.iter().enumerate().filter_map(|(i, o)| {
            let k = o.known.as_ref().filter(|k| k.kept != o.draft)?;
            Some((i, o.path.clone(), Known { kept: k.kept.clone(), lines: Vec::new(), picture: None, ..*k }, o.draft.clone()))
        }).collect();
        self.busy = Some(closes);
        let (to, waker, h) = (self.news.0.clone(), ctx.waker(), self.hwnd);
        shell::aside(move || {
            let _writes = shell::WRITES.lock();
            let (mut done, mut wrong) = (Vec::new(), None);
            for (i, path, known, draft) in jobs {
                match keep(h, &path, &known, &draft) {
                    Ok(p) => done.push((i, p)),
                    Err(e) => {
                        wrong = Some((i, e));
                        break;
                    }
                }
            }
            let _ = to.send(News::Kept(done, wrong));
            waker.iter().for_each(|w| w.wake());
        });
    }

    /// Text that can be changed, on the line at `y`.
    fn edit(&mut self, ui: &mut Ui, n: usize, r: Rect, size: f32) {
        let now = self.now;
        let (field, text) = &mut self.all[now].draft.words[n];
        let theme = &mut ui.ctx.theme;
        let was = (theme.control_height, theme.body_size, theme.accent);
        // The hint has this color.
        (theme.control_height, theme.body_size, theme.accent) = (r.height(), size, if *field == Field::Name { LIGHT } else { SAID });
        let label = field.label().trim_end_matches(':');
        let edit = TextEdit::new(text).hint(field.hint()).width(r.width()).plain();
        let res = ui.in_rect((label, now), r, |ui| ui.add(edit));
        (ui.ctx.theme.control_height, ui.ctx.theme.body_size, ui.ctx.theme.accent) = was;
        if let Some(n) = ui.access(res.id, rust_glass::accessibility::Role::TextInput, r) {
            n.label(label);
        }
        let has = ui.ctx.has_focus(res.id);
        if has || res.hovered {
            ui.painter().fill(rect(r.min.x, r.max.y - 1.0, r.width(), 1.0), 0.0, LIGHT.alpha(if has { 0.9 } else { 0.4 }));
        }
    }

    fn check(ui: &mut Ui, label: &str, on: &mut bool, at: Vec2) -> bool {
        let r = look::press(ui, Id::new(label), &format!("{label}, {}", if *on { "on" } else { "off" }), rect(at.x, at.y - 9.0, 84.0, 18.0));
        let b = rect(at.x + 1.0, at.y - 6.5, 13.0, 13.0);
        let mut p = ui.painter();
        p.gradient(b, 2.0, Color::hex(0xDCE8F8), Color::WHITE, vec2(0.0, 1.0));
        p.stroke(b.shrink(0.5), 2.0, 1.0, if r.hovered { DEEP } else { Color::hex(0x7FA9DC) });
        if *on {
            p.line(b.min + vec2(3.0, 6.5), b.min + vec2(5.5, 9.5), 2.0, Color::hex(0x2A8A2A));
            p.line(b.min + vec2(5.5, 9.5), b.min + vec2(10.5, 3.0), 2.0, Color::hex(0x2A8A2A));
        }
        drop(p);
        ui.focus_ring(r.id, b, 2.0);
        look::line(ui, label, 10.8, Weight::Regular, GREY, at.x + 19.0, at.y);
        if r.clicked {
            *on = !*on;
        }
        r.clicked
    }

    /// Words that do something.
    fn link(ui: &mut Ui, id: &str, label: &str, text: &str, x: f32, y: f32, room: f32) -> bool {
        let l = look::fit(ui, text, &TextStyle::new(10.8), room);
        let b = rect(x - 2.0, y - 9.0, l.size.x + 4.0, 18.0);
        let r = look::press(ui, Id::new(id), label, b);
        ui.painter().text(vec2(x, (y - l.size.y / 2.0).round()), &l, if r.hovered { LIGHT } else { DEEP });
        ui.painter().fill(rect(x, y + 7.0, l.size.x, 1.0), 0.0, DEEP.alpha(if r.hovered { 0.6 } else { 0.25 }));
        ui.focus_ring(r.id, b, 2.0);
        r.clicked
    }
}

impl App for Properties {
    fn window_created(&mut self, _: &mut Context, window: &Host) {
        let moved = (std::process::id() / 4 % 5) as f32 * 24.0 - 48.0;
        self.hwnd = window::dress(window, SIZE, false, moved).unwrap_or_default();
    }

    fn setup(&mut self, ctx: &mut Context) {
        look::setup(ctx);
        self.art = look::art(ctx, [FRAME, PARTS]);
    }

    fn close_requested(&mut self, ctx: &mut Context) -> bool {
        if self.busy.is_some() {
            // It closes when all is written.
            self.busy = Some(true);
            return false;
        }
        self.stop.store(true, Ordering::Relaxed);
        window::close(ctx, self.hwnd)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        window::moves(ctx, self.hwnd);
        self.hear(ctx);
        self.ask(ctx);
        let (f, zoomed) = window::place(ctx, self.hwnd);
        let (enter, escape) = (ctx.input.keys.iter().any(|k| k.0 == Key::Enter), ctx.input.keys.iter().any(|k| k.0 == Key::Escape));
        let (mut ok, mut cancel, mut apply, mut other) = (false, false, false, false);
        region(ctx, "properties", ctx.screen, |ui| {
            let Some([frame, parts]) = self.art else { return };
            window::frame(ui, frame, PARTS_SIZE, f, [60.0; 4]);
            window::title(ui, parts, self.hwnd, f, zoomed, TITLE, false);
            let (o, end) = (f.min + vec2(NEAR, NEAR), f.max.x - FAR - 22.0);
            let one = &self.all[self.now];
            if let Some(i) = one.image {
                ui.painter().image(Rect::from_min_size(o + vec2(12.0, 44.0), SHEET), 0.0, i, rect(0.0, 0.0, 1.0, 1.0), Color::WHITE);
            }
            let many = self.all.len();
            if many > 1 {
                for (label, x, by) in [("Previous", 22.0, many - 1), ("Next", 44.0, 1)] {
                    let b = Rect::from_center_size(o + vec2(x, 50.0), vec2(20.0, 20.0));
                    let r = look::press(ui, Id::new(label), label, b);
                    let ink = if r.hovered { LIGHT } else { Color::hex(0x7F9DC4) };
                    for n in 0..7 {
                        let n = n as f32;
                        let x = if by == 1 { b.center().x - 3.0 + n } else { b.center().x + 3.0 - n };
                        ui.painter().fill(Rect::from_center_size(vec2(x, b.center().y), vec2(1.2, 12.0 - n * 1.8)), 0.0, ink);
                    }
                    ui.focus_ring(r.id, b, 4.0);
                    if r.clicked {
                        self.now = (self.now + by) % many;
                        (self.error, other) = (None, true);
                        ui.ctx.set_focus(None);
                        ui.ctx.request_repaint();
                    }
                }
                look::line(ui, &format!("{} of {many}", self.now + 1), 10.8, Weight::Regular, GREY, o.x + 62.0, o.y + 50.0);
            }
            let one = &self.all[self.now];
            let (path, x) = (one.path.clone(), o.x + 252.0);
            if one.known.is_some() {
                self.edit(ui, 0, rect(x, o.y + 40.0, end - x - 150.0, 28.0), 17.5);
            }
            if Self::link(ui, "windows", "Open the properties of Windows", "more from Windows", end - 106.0, o.y + 50.0, 120.0) {
                other = true;
                if let Err(e) = shell::verb(self.hwnd, std::slice::from_ref(&path), "properties") {
                    self.error = Some(format!("Windows can't show more: {}", e.message()));
                }
            }
            let one = &mut self.all[self.now];
            let mut y = o.y + 78.0;
            if let Some(k) = &one.known {
                let (_, ending) = halves(&path, k.folder);
                let kind = shell::type_name(&path.file_name().unwrap_or_default().to_string_lossy(), k.folder);
                let kind = if ending.is_empty() { kind } else { format!("{kind} ({ending})") };
                look::line(ui, &kind, 11.2, Weight::Regular, GREY, x, y);
                y += 26.0;
                let mut boxes = o.y + 104.0;
                if !k.folder {
                    other |= Self::check(ui, "Read-only", &mut one.draft.read_only, vec2(end - 84.0, boxes));
                    boxes += 20.0;
                }
                other |= Self::check(ui, "Hidden", &mut one.draft.hidden, vec2(end - 84.0, boxes));
                let mut lines = k.lines.clone();
                if k.folder {
                    let said = match one.count {
                        Some(((size, files, folders), done)) => format!("{}{}", shelf::size(size), if done { format!(" - {files} {}, {folders} {}", Kind::Other.word(files).trim_start_matches("other "), Kind::Folder.word(folders)) } else { " so far\u{2026}".into() }),
                        None => "Counting\u{2026}".into(),
                    };
                    lines.insert(0, ("Size:", said));
                }
                let value = x + 78.0;
                for (label, text) in lines {
                    look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
                    let l = look::fit(ui, &text, &TextStyle::new(10.8), end - value - 92.0);
                    ui.painter().text(vec2(value, (y - l.size.y / 2.0).round()), &l, NAME);
                    y += 18.0;
                }
                if let Some(folder) = path.parent() {
                    look::line(ui, "Stored in:", 10.8, Weight::Regular, GREY, x, y);
                    if Self::link(ui, "stored in", "Show it in its folder", &folder.display().to_string(), value, y, end - value) {
                        other = true;
                        files::show_with(Some(folder), Some(&path));
                    }
                    y += 22.0;
                }
                for n in 1..self.all[self.now].draft.words.len() {
                    let label = self.all[self.now].draft.words[n].0.label();
                    look::line(ui, label, 10.8, Weight::Regular, GREY, x, y);
                    self.edit(ui, n, Rect { min: vec2(value, y - 9.0), max: vec2(end, y + 9.0) }, 10.8);
                    y += 19.0;
                }
            }
            let low = f.max.y - FAR - 42.0;
            let new = self.is_new();
            for (n, label) in ["OK", "Cancel", "Apply"].into_iter().enumerate() {
                let b = rect(end - 288.0 + 98.0 * n as f32, low, 92.0, 24.0);
                let on = self.busy.is_none() && (label != "Apply" || new);
                let was = ui.opacity;
                ui.opacity *= if on { 1.0 } else { 0.45 };
                let clicked = look::button(ui, label, label, b) && on;
                ui.opacity = was;
                match label {
                    "OK" => ok = clicked,
                    "Cancel" => cancel = clicked,
                    _ => apply = clicked,
                }
            }
            let (said, color) = match &self.error {
                Some(e) => (e.as_str(), RED),
                None if self.busy.is_some() => ("Writing\u{2026}", GREY),
                None => ("", GREY),
            };
            let l = ui.layout_text(said, &TextStyle::new(10.8).wrap(end - 288.0 - o.x - 36.0));
            ui.painter().text(vec2(o.x + 20.0, (low + 12.0 - l.size.y / 2.0).round()), &l, color);
        });
        // A key that already pressed something here means nothing more.
        let free = self.busy.is_none() && !(ok || cancel || apply || other);
        if apply {
            self.apply(ctx, false);
        } else if ok || enter && free {
            if self.is_new() {
                self.apply(ctx, true);
            } else {
                self.close_requested(ctx);
            }
        } else if cancel || escape && free {
            self.close_requested(ctx);
        }
    }
}
